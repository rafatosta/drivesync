//! Immutable presentation contracts; activity outcomes do not by themselves establish convergence.
use crate::{
    models::{FileKind, SyncRootId},
    AccountId, SynchronizationItem, SynchronizationPending, SynchronizationWait,
};
use std::{collections::BTreeMap, sync::Arc, time::Instant};

/// Opaque process-local identity. Equality includes worker session, producer and generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ActivityKey {
    pub(super) session: u64,
    pub(super) namespace: Namespace,
    pub(super) producer: u64,
    pub(super) generation: u64,
    pub(super) serial: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub(super) enum Namespace {
    Coordination,
    Operation,
    Storage,
    Observation,
    Analysis,
    Verification,
}
impl ActivityKey {
    /// Opaque numeric components for equality across a process-local transport.
    pub fn parts(self) -> [u64; 5] {
        [
            self.session,
            self.namespace as u64,
            self.producer,
            self.generation,
            self.serial,
        ]
    }
}

/// A producer span can change phase in place. Progress and waits preserve the occurrence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepId {
    pub activity: ActivityKey,
    pub transition: u64,
}

macro_rules! categories {
    ($name:ident { $($variant:ident => $key:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[non_exhaustive]
        pub enum $name { $($variant),+ }
        impl $name {
            /// Stable semantic identifier for localized presentation.
            pub fn key(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }
        }
    }
}
categories!(ActionKind {
    Prepare => "sync.prepare", CheckLocal => "sync.check-local", CheckRemote => "sync.check-remote",
    Analyze => "sync.analyze", Download => "sync.download", Upload => "sync.upload",
    CreateFolder => "sync.create-folder", Move => "sync.move", Rename => "sync.rename",
    Trash => "sync.trash", ProjectShortcut => "sync.project-shortcut", UpdateInformation => "sync.update-information",
    Verify => "sync.verify", Recover => "sync.recover", RecordConflict => "sync.record-conflict",
    ReadInformation => "sync.read-information"
});
categories!(StepKind {
    Prepare => "step.prepare", ReadInformation => "step.read-information",
    ReadLocal => "step.read-local", ReadRemote => "step.read-remote", ReadChanges => "step.read-changes",
    CheckAccess => "step.check-access", CheckIdentity => "step.check-identity", CheckDestination => "step.check-destination",
    CheckPreconditions => "step.check-preconditions", Analyze => "step.analyze", PrepareTransfer => "step.prepare-transfer",
    Transfer => "step.transfer", Hash => "step.hash", VerifyIntegrity => "step.verify-integrity",
    Dispatch => "step.dispatch", UpdateStatus => "step.update-status", RequestObservation => "step.request-observation",
    Apply => "step.apply", Publish => "step.publish", Persist => "step.persist", Confirm => "step.confirm",
    CheckPriorEffect => "step.check-prior-effect", Recover => "step.recover", ResolveParents => "step.resolve-parents",
    AwaitConfirmation => "step.await-confirmation", AwaitResource => "step.await-resource",
    Compare => "step.compare", Deliver => "step.deliver", RollBack => "step.roll-back"
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    ToLocal,
    ToRemote,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitReason {
    Resource,
    Ownership,
    LocalIo,
    Authorization,
    Provider,
    Response,
    Retry,
    Continuation,
    Queue,
    NextObservation,
    Verification,
    Confirmation(SynchronizationWait),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityState {
    Running,
    Waiting(WaitReason),
    Finished(Outcome),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Confirmed,
    Failed,
    Skipped,
    Interrupted,
    Unconfirmed,
    Inconclusive,
}

/// Independent quantities. In particular, submitted bytes are distinct from confirmed bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Bytes,
    BytesRead,
    BytesReceived,
    BytesWritten,
    BytesSubmitted,
    BytesSubmittedThisAttempt,
    BytesConfirmed,
    BytesHashed,
    Requests,
    Pages,
    Items,
    Ancestors,
    RecoveryRecords,
    Records,
    Files,
    Observations,
    EntriesVisited,
    EntriesCompleted,
    Directories,
    SnapshotItems,
    ChecksumsReused,
    ItemsCompared,
    PagesReceived,
    PagesRequested,
    ItemsCollected,
    DirectoriesPending,
    Changes,
    ItemsChecked,
    Queries,
    Analyses,
    PlanOperations,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quantity {
    pub unit: Unit,
    pub processed: u64,
    pub total: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    Unavailable,
    Indeterminate,
    Partial,
    Determined,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub coverage: Coverage,
    /// Preferred display quantity for this measurement, when one exists.
    pub primary: Option<Quantity>,
    pub quantities: Vec<Quantity>,
}
impl Progress {
    pub(crate) fn empty(coverage: Coverage) -> Self {
        Self {
            coverage,
            primary: None,
            quantities: Vec::new(),
        }
    }
    pub(crate) fn measured(quantities: Vec<Quantity>) -> Self {
        let coverage = if quantities.is_empty() {
            Coverage::Indeterminate
        } else if quantities.iter().all(|q| q.total.is_some()) {
            Coverage::Determined
        } else {
            Coverage::Partial
        };
        Self {
            coverage,
            primary: quantities.first().copied(),
            quantities,
        }
    }
}
#[derive(Debug, Clone)]
pub struct Step {
    pub id: StepId,
    /// Mean bytes per second in the current transfer attempt, when sampled long enough.
    pub bytes_per_second: Option<u64>,
    pub kind: StepKind,
    pub state: ActivityState,
    pub progress: Progress,
    pub item: Option<SynchronizationItem>,
    pub started: Instant,
    pub updated: Instant,
}
#[derive(Debug, Clone)]
pub struct CompletedStep {
    pub step: Step,
    pub outcome: Outcome,
}
#[derive(Debug, Clone)]
/// One operational purpose within one worker lifetime. All steps belong to this action.
pub struct Action {
    pub id: ActivityKey,
    pub account: AccountId,
    pub root: SyncRootId,
    pub session: u64,
    pub kind: ActionKind,
    pub item: Option<SynchronizationItem>,
    pub item_kind: Option<FileKind>,
    /// Source of the item currently submitted to analysis.
    pub analysis_origin: Option<crate::models::ObservationOrigin>,
    pub direction: Option<Direction>,
    pub state: ActivityState,
    pub started: Instant,
    pub updated: Instant,
    /// First entry is the selected current step. Remaining entries are simultaneous related work.
    pub steps: Vec<Step>,
    pub progress: Progress,
    pub last_transfer: Option<CompletedStep>,
    /// A causal peer can already have left the current view.
    pub related: Option<ActivityKey>,
}
impl Action {
    /// The most specific currently selected stage, with its own progress.
    pub fn current_step(&self) -> Option<&Step> {
        self.steps.first()
    }
}

#[derive(Debug, Clone)]
pub struct ActionResult {
    pub id: ActivityKey,
    pub kind: ActionKind,
    pub item: Option<SynchronizationItem>,
    pub finished: Instant,
    pub outcome: Outcome,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifecycle {
    NotStarted,
    Starting,
    Active,
    Stopping,
    Closed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operational {
    Working,
    Waiting,
    Idle,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Convergence {
    Unverified,
    Checking,
    Confirmed,
    Stale,
    Pending,
    CannotConfirm,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Summary {
    NotStarted,
    Starting,
    Synchronizing,
    Checking,
    Waiting,
    NeedsAttention,
    Synchronized,
    Unverified,
    Stopping,
    Stopped,
    Unavailable,
}
#[derive(Debug, Clone, Default)]
pub struct Attention {
    pub conflicts: usize,
    pub failures: usize,
    pub pending: usize,
    pub intervention: bool,
    pub unconfirmed_effects: bool,
}
impl Attention {
    /// Reported conflicts, failures, or intervention that warrant a problem indicator.
    pub fn has_problem(&self) -> bool {
        self.conflicts > 0 || self.failures > 0 || self.intervention
    }

    pub fn required(&self) -> bool {
        self.has_problem() || self.pending > 0 || self.unconfirmed_effects
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Functional {
    Checking,
    Synchronizing,
    Converged,
    NotEstablished,
    Interrupted,
    Unavailable,
}
#[derive(Debug, Clone)]
/// Orthogonal state dimensions and their compact presentation classification.
pub struct State {
    pub functional: Functional,
    pub lifecycle: Lifecycle,
    pub operational: Operational,
    pub convergence: Convergence,
    pub available: bool,
    pub attention: Attention,
    pub summary: Summary,
}
#[derive(Debug, Clone)]
/// Last successful audit, retained as history when its capture revision or effect epoch expires.
pub struct AuditHorizon {
    /// Both the capture revision and effect epoch still match this root sample.
    pub current: bool,
    pub epoch: u64,
    pub capture_revision: u64,
    pub checked: Instant,
    pub complete: bool,
    pub coverage_complete: bool,
    pub converged_items: usize,
    pub ignored_items: usize,
    pub preferences: crate::SynchronizationPreferences,
    pub inventory_items: usize,
    pub unresolved_conflicts: usize,
    pub unconfirmed_operations: usize,
}
#[derive(Debug, Clone)]
pub struct UnattachedStep {
    pub parent: ActivityKey,
    pub step: Step,
}

#[derive(Debug, Clone)]
/// Immutable sample for a configured synchronization scope. Revision restarts with the session.
pub struct RootView {
    /// Time of the source publication, on the process monotonic clock.
    pub updated: Instant,
    pub audit_in_progress: bool,
    pub root: SyncRootId,
    pub account: AccountId,
    pub session: u64,
    pub revision: u64,
    pub state: State,
    pub actions: Vec<Arc<Action>>,
    pub featured: Option<Arc<Action>>,
    pub progress: Progress,
    pub pending: Vec<SynchronizationPending>,
    pub source_waits: Vec<SynchronizationWait>,
    /// A referenced ancestor was absent from the independently sampled inputs.
    pub unattached_steps: Vec<UnattachedStep>,
    pub recent: Vec<ActionResult>,
    pub audit: Option<AuditHorizon>,
}
/// The current Engine supports one configured root per account.
#[derive(Debug, Clone)]
pub struct AccountView {
    pub account: AccountId,
    pub revision: u64,
    pub state: State,
    pub root: Option<Arc<RootView>>,
}
impl AccountView {
    pub fn actions(&self) -> &[Arc<Action>] {
        self.root.as_ref().map_or(&[], |r| r.actions.as_slice())
    }
    pub fn featured(&self) -> Option<&Arc<Action>> {
        self.root.as_ref()?.featured.as_ref()
    }
    pub fn progress(&self) -> Option<&Progress> {
        Some(&self.root.as_ref()?.progress)
    }
}
#[derive(Debug, Clone)]
/// Connection-wide composition. Shared action instances can also be found under each account.
pub struct EngineView {
    pub revision: u64,
    pub state: State,
    pub accounts: BTreeMap<AccountId, Arc<AccountView>>,
    pub active_accounts: usize,
    pub working_accounts: usize,
    pub waiting_accounts: usize,
    pub attention_accounts: usize,
    pub actions: Vec<Arc<Action>>,
    pub featured: Option<Arc<Action>>,
    pub progress: Coverage,
}

/// Independent latest-value cursor. Dropping it releases the cursor only.
pub struct ViewSubscription<T>(pub(crate) tokio::sync::watch::Receiver<Arc<T>>);
impl<T> ViewSubscription<T> {
    /// Reads and acknowledges the newest immutable publication.
    pub fn current(&mut self) -> Arc<T> {
        self.0.borrow_and_update().clone()
    }
    /// Waits without a caller runtime. A removed account or dropped Engine closes its channel.
    pub async fn changed(&mut self) -> Option<Arc<T>> {
        self.0.changed().await.ok()?;
        Some(self.current())
    }
}
