//! Latest-value coordination and module snapshots for a single synchronization session.

use super::*;
use crate::activity::{ActivityId, ActivityModule, ActivityReference, DiagnosticWriter, Recent};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

pub(super) const DETAIL_LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lifecycle {
    Starting,
    Active,
    Stopping,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Preparing,
    Ownership,
    Recovery,
    Admission,
    AnalysisDispatch,
    Execution,
    SourceUpdate,
    Refresh,
    ConflictPersistence,
    Evaluation,
}

#[derive(Clone)]
pub(crate) struct Coordination {
    pub(crate) identity: ActivityReference,
    pub(crate) correlation: Option<CorrelationReference>,
    pub(crate) phase: Phase,
    pub(crate) started: Instant,
    pub(crate) ended: Option<Instant>,
    pub(crate) dispatch: Option<Dispatch>,
}

#[derive(Clone)]
pub(crate) struct Dispatch {
    pub(crate) id: Id,
    pub(crate) action: OperationAction,
    pub(crate) item: SynchronizationItem,
    pub(crate) kind: Option<crate::models::FileKind>,
    pub(crate) outcome: Option<OperationResultStatus>,
    pub(crate) failure: Option<operations::models::OperationFailure>,
}

struct Journal {
    results: Recent<Coordination>,
    next: u64,
    current: BTreeMap<u64, Coordination>,
    recent: Recent<Coordination>,
    overwritten: u64,
    revision: u64,
}

type Publication = Arc<dyn Fn(Arc<RootSnapshot>) + Send + Sync>;

pub(crate) struct Coordinator {
    scope: Scope,
    session: u64,
    journal: Mutex<Journal>,
    frame: Mutex<Arc<Functional>>,
    pub(super) epoch: Arc<AtomicU64>,
    pub(crate) horizon: std::sync::OnceLock<Arc<AtomicU64>>,
    pub(crate) audit: Mutex<AuditState>,
    active: AtomicBool,
    item_pending: Mutex<Vec<SynchronizationPending>>,
    pub(crate) initial_remote: AtomicBool,
    publication: Mutex<Option<Publication>>,
    publication_requests: Mutex<Option<mpsc::UnboundedSender<tokio::sync::oneshot::Sender<()>>>>,
    pub(super) ready: tokio::sync::Notify,
}

impl Coordinator {
    pub(super) fn new(config: &OrchestratorConfig) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Arc::new(Self {
            scope: Scope {
                account: config.roots.account_id.clone(),
                root: config.sync_root_id.clone(),
            },
            session: NEXT.fetch_add(1, Ordering::Relaxed),
            journal: Mutex::new(Journal {
                next: 0,
                current: BTreeMap::new(),
                results: Recent::new(DETAIL_LIMIT),
                recent: Recent::new(DETAIL_LIMIT),
                overwritten: 0,
                revision: 0,
            }),
            frame: Mutex::new(Arc::new(Functional::default())),
            audit: Mutex::default(),
            epoch: Arc::default(),
            horizon: Default::default(),
            active: AtomicBool::new(false),
            item_pending: Mutex::default(),
            initial_remote: AtomicBool::new(false),
            publication: Mutex::default(),
            publication_requests: Mutex::default(),
            ready: tokio::sync::Notify::new(),
        })
    }

    /// Session-scoped projection is synchronous with snapshot publication. Progress may be
    /// coalesced, but a functional boundary must reach account and global consumers before
    /// the worker dispatches the corresponding material effect.
    pub(crate) fn bind_publication(
        &self,
        initialize: impl FnOnce(),
        publish: impl Fn(Arc<RootSnapshot>) + Send + Sync + 'static,
    ) {
        let mut publication = self.publication.lock().unwrap();
        // Initial projection and listener registration share the publication lock. A
        // snapshot cannot advance between the initial read and the account's binding.
        initialize();
        *publication = Some(Arc::new(publish));
    }

    /// A closed supervisor cannot acknowledge admission; callers must stop dispatch.
    pub(super) async fn publish_boundary(&self) -> bool {
        let (send, receive) = tokio::sync::oneshot::channel();
        let requests = self.publication_requests.lock().unwrap().clone();
        let Some(requests) = requests else {
            return true;
        };
        requests.send(send).is_ok() && receive.await.is_ok()
    }

    pub(super) fn mark_ready(&self) {
        self.active.store(true, Ordering::Release);
        self.ready.notify_one();
    }

    pub(super) fn is_ready(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub(super) fn begin(
        self: &Arc<Self>,
        phase: Phase,
        correlation: Option<CorrelationReference>,
    ) -> Span {
        self.begin_with_dispatch(phase, correlation, None)
    }

    pub(super) fn begin_with_dispatch(
        self: &Arc<Self>,
        phase: Phase,
        correlation: Option<CorrelationReference>,
        dispatch: Option<Dispatch>,
    ) -> Span {
        let mut journal = self.journal.lock().unwrap();
        journal.next += 1;
        journal.revision += 1;
        let identity = ActivityReference {
            module: ActivityModule::Orchestrator,
            producer: self.session,
            session: self.session,
            account: self.scope.account.clone(),
            root: Some(self.scope.root.clone()),
            id: ActivityId(journal.next),
        };
        let correlation = correlation.filter(|reference| {
            reference.0.account == self.scope.account
                && reference.0.root.as_ref() == Some(&self.scope.root)
        });
        let id = journal.next;
        journal.current.insert(
            id,
            Coordination {
                identity: identity.clone(),
                correlation,
                phase,
                started: Instant::now(),
                ended: None,
                dispatch,
            },
        );
        Span {
            coordinator: self.clone(),
            identity,
        }
    }

    pub(crate) fn capture_revision(&self) -> u64 {
        self.horizon.get().map_or(0, |r| r.load(Ordering::SeqCst))
    }

    pub(crate) fn item_pending(&self) -> Vec<SynchronizationPending> {
        self.item_pending.lock().unwrap().clone()
    }

    pub(super) fn update(&self, worker: &Orchestrator, plan: Option<Plan>) {
        *self.item_pending.lock().unwrap() = worker.pending.values().cloned().collect();
        self.initial_remote.store(
            worker.initial_sync.phase == super::initial_sync::Phase::Remote,
            Ordering::Release,
        );
        let mut conflicts = 0;
        let mut failures = 0;
        let mut intervention = false;
        let mut unconfirmed = false;
        for (_, issue) in worker.blockers.values() {
            conflicts += usize::from(issue.kind == SynchronizationIssueKind::Conflict);
            failures += usize::from(is_failure(issue.kind));
            intervention |= requires_intervention(issue);
            unconfirmed |= matches!(
                issue.kind,
                SynchronizationIssueKind::RecoveryRequired
                    | SynchronizationIssueKind::TrashRecoveryRequired
            );
        }
        let mut frame = Functional {
            verification_episode: 0,
            verification_started: None,
            pending_count: worker.pending.len(),
            queued_plans: worker.queued.len(),
            active_plans: worker.active_items.len(),
            pending: worker
                .pending
                .values()
                .take(DETAIL_LIMIT)
                .cloned()
                .collect(),
            blocked_count: worker.blockers.len(),
            conflicts,
            failures,
            intervention,
            unconfirmed,
            source_issues: worker.sources.clone(),
            reading_sources: worker.scanning_sources.clone(),
            verification: worker.verification(),
            awaiting_refresh: worker.refresh_after.is_some() || worker.affected.pending(),
            recovery_required: worker.recovery_failed,
            operations: worker.operation_counts,
            plan: plan.or_else(|| {
                (!worker.active_items.is_empty())
                    .then(|| self.frame.lock().unwrap().plan.clone())
                    .flatten()
            }),
        };
        let mut previous = self.frame.lock().unwrap();
        frame.verification_episode = previous.verification_episode;
        if frame.verifying() {
            frame.verification_started =
                Some(previous.verification_started.unwrap_or_else(Instant::now));
            if previous.verification_started.is_none() {
                frame.verification_episode += 1;
            }
        }
        if **previous != frame {
            *previous = Arc::new(frame);
        }
    }
}

fn requires_intervention(issue: &SynchronizationIssue) -> bool {
    !issue.retryable
        && !matches!(
            issue.kind,
            SynchronizationIssueKind::Deferred
                | SynchronizationIssueKind::DeferredFor(_)
                | SynchronizationIssueKind::PreconditionFailed
        )
}

#[cfg(test)]
mod attention_tests {
    use super::*;

    #[test]
    fn non_retryable_verification_wait_is_not_intervention() {
        let wait = SynchronizationIssue {
            kind: SynchronizationIssueKind::DeferredFor(SynchronizationWait::RemoteObservation),
            retryable: false,
        };
        assert!(!requires_intervention(&wait));
        assert!(requires_intervention(&SynchronizationIssue {
            kind: SynchronizationIssueKind::RecoveryRequired,
            retryable: false,
        }));
    }
}

pub(super) struct Span {
    coordinator: Arc<Coordinator>,
    pub(super) identity: ActivityReference,
}

impl Span {
    pub(super) fn finish_dispatch(
        self,
        confirmed: bool,
        status: OperationResultStatus,
        failure: Option<operations::models::OperationFailure>,
    ) {
        let mut journal = self.coordinator.journal.lock().unwrap();
        if let Some(dispatch) = journal
            .current
            .get_mut(&self.identity.id.0)
            .and_then(|c| c.dispatch.as_mut())
        {
            dispatch.failure = failure;
            dispatch.outcome = Some(
                if !confirmed && status == OperationResultStatus::Succeeded {
                    OperationResultStatus::Unconfirmed
                } else {
                    status
                },
            );
        }
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let mut journal = self.coordinator.journal.lock().unwrap();
        if let Some(mut record) = journal.current.remove(&self.identity.id.0) {
            record.ended = Some(Instant::now());
            journal.revision += 1;
            if record.dispatch.is_some() {
                journal.results.push(record.clone());
            }
            journal.overwritten += u64::from(journal.recent.push(record));
        }
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct Functional {
    pub(crate) verification_episode: u64,
    pub(crate) verification_started: Option<Instant>,
    pub(crate) pending_count: usize,
    pub(crate) queued_plans: usize,
    pub(crate) active_plans: usize,
    pub(crate) pending: Vec<SynchronizationPending>,
    pub(crate) blocked_count: usize,
    pub(crate) conflicts: usize,
    pub(crate) unconfirmed: bool,
    pub(crate) failures: usize,
    pub(crate) intervention: bool,
    pub(crate) source_issues: BTreeMap<Source, Option<SynchronizationIssue>>,
    pub(crate) reading_sources: std::collections::BTreeSet<Source>,
    pub(crate) verification: SynchronizationVerification,
    pub(crate) awaiting_refresh: bool,
    pub(crate) recovery_required: bool,
    pub(crate) plan: Option<Plan>,
    pub(crate) operations: OperationCounts,
}

impl Functional {
    fn verifying(&self) -> bool {
        self.awaiting_refresh
            || self.pending.iter().any(|p| {
                matches!(
                    p.issue.kind,
                    SynchronizationIssueKind::DeferredFor(
                        SynchronizationWait::ItemVerification { .. }
                    )
                )
            })
    }
}

impl Default for Functional {
    fn default() -> Self {
        Self {
            verification_episode: 0,
            verification_started: None,
            pending_count: 0,
            queued_plans: 0,
            active_plans: 0,
            pending: Vec::new(),
            blocked_count: 0,
            conflicts: 0,
            unconfirmed: false,
            failures: 0,
            intervention: false,
            source_issues: BTreeMap::new(),
            reading_sources: Default::default(),
            verification: SynchronizationVerification {
                local_read: false,
                remote_read: false,
            },
            awaiting_refresh: false,
            recovery_required: false,
            plan: None,
            operations: OperationCounts::default(),
        }
    }
}

/// Session totals at the functional admission, dispatch and receipt boundaries.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OperationCounts {
    pub(crate) admitted: u64,
    pub(crate) dispatched: u64,
    pub(crate) confirmed: u64,
    pub(crate) unconfirmed: u64,
    pub(crate) abandoned_before_dispatch: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) item: SynchronizationItem,
    pub(crate) total: usize,
    pub(crate) confirmed: usize,
    pub(crate) executing_step: u64,
    pub(crate) awaiting_execution: usize,
    pub(crate) awaiting_dependency: usize,
    pub(crate) remaining_steps: Vec<(u64, Vec<u64>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FunctionalState {
    Interrupted,
    Failed,
    Unavailable,
    VerificationPending,
    WorkPending,
    ConvergenceNotEstablished,
}

/// Root-level progress describes dynamic work with optional plan-local limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProgressCoverage {
    Unavailable,
    Indeterminate,
    PartiallyKnown,
}

#[derive(Clone, Default)]
pub(crate) struct AuditState {
    pub(crate) running: bool,
    pub(crate) failed: bool,
    pub(crate) evidence: Option<Arc<AuditEvidence>>,
}

/// Evidence belongs to the captured horizon at admission.
pub(crate) struct AuditEvidence {
    pub(crate) audit: SynchronizationAudit,
    pub(crate) requested: Instant,
    pub(crate) horizon: u64,
}

/// Sources are read independently. `observed` is the supervisor read time.
pub(crate) struct Observed<T> {
    pub(crate) observed: Instant,
    pub(crate) value: T,
}

#[cfg_attr(test, derive(Clone))]
pub(crate) struct RootSnapshot {
    pub(crate) scope: Scope,
    pub(crate) session: u64,
    pub(crate) revision: u64,
    pub(crate) at: Instant,
    pub(crate) lifecycle: Lifecycle,
    pub(crate) state: FunctionalState,
    pub(crate) progress: ProgressCoverage,
    pub(crate) queued_commands: Option<usize>,
    pub(crate) coordination: Option<Coordination>,
    journal_revision: u64,
    pub(crate) recent: Arc<[Coordination]>,
    pub(crate) results: Arc<[Coordination]>,
    pub(crate) audit: Option<Arc<AuditEvidence>>,
    pub(crate) audit_running: bool,
    pub(crate) audit_failed: bool,
    pub(crate) horizon: u64,
    pub(crate) epoch: u64,
    pub(crate) overwritten: u64,
    pub(crate) work: Arc<Functional>,
    pub(crate) detectors: Arc<Observed<crate::detectors::activity::Snapshot>>,
    pub(crate) operations: Arc<Observed<Option<operations::ActivitySnapshot>>>,
    pub(crate) inventory: Arc<Observed<crate::inventory::ActivitySnapshot>>,
    pub(crate) analyzer: Arc<Observed<AnalyzerSnapshot>>,
}

#[derive(Clone)]
pub(crate) struct Snapshots(watch::Receiver<Arc<RootSnapshot>>);

impl Snapshots {
    pub(crate) fn latest(&self) -> Arc<RootSnapshot> {
        self.0.borrow().clone()
    }

    #[cfg(test)]
    pub(crate) async fn changed(&mut self) -> Option<Arc<RootSnapshot>> {
        self.0.changed().await.ok()?;
        Some(self.0.borrow_and_update().clone())
    }
}

pub(super) struct Consolidator {
    pub(super) coordinator: Arc<Coordinator>,
    pub(super) detectors: ActivityInbox,
    pub(super) operations: OperationsInbox,
    pub(super) inventory: InventoryInbox,
    pub(super) analyzer: AnalyzerInbox,
    sender: watch::Sender<Arc<RootSnapshot>>,
    publication_requests: mpsc::UnboundedReceiver<tokio::sync::oneshot::Sender<()>>,
    latest: Arc<RootSnapshot>,
    trace: bool,
}

impl Consolidator {
    pub(super) fn new(
        coordinator: Arc<Coordinator>,
        detectors: ActivityInbox,
        operations: OperationsInbox,
        inventory: InventoryInbox,
        analyzer: AnalyzerInbox,
    ) -> (Self, Snapshots) {
        let (send, publication_requests) = mpsc::unbounded_channel();
        *coordinator.publication_requests.lock().unwrap() = Some(send);
        let at = Instant::now();
        let latest = Arc::new(RootSnapshot {
            scope: coordinator.scope.clone(),
            session: coordinator.session,
            revision: 0,
            at,
            lifecycle: Lifecycle::Starting,
            state: FunctionalState::ConvergenceNotEstablished,
            progress: ProgressCoverage::Indeterminate,
            queued_commands: Some(0),
            coordination: None,
            recent: Arc::from([]),
            results: Arc::from([]),
            journal_revision: 0,
            audit: None,
            audit_running: false,
            audit_failed: false,
            horizon: coordinator.capture_revision(),
            epoch: 0,
            overwritten: 0,
            work: coordinator.frame.lock().unwrap().clone(),
            detectors: observed(at, detectors.snapshot()),
            operations: observed(at, operations.snapshot()),
            inventory: observed(at, inventory.snapshot()),
            analyzer: observed(at, analyzer.snapshot()),
        });
        let (sender, receiver) = watch::channel(latest.clone());
        (
            Self {
                coordinator,
                detectors,
                operations,
                inventory,
                analyzer,
                sender,
                publication_requests,
                latest,
                trace: std::env::var_os("DRIVESYNC_TRACE_ORCHESTRATOR")
                    .is_some_and(|value| value == "1"),
            },
            Snapshots(receiver),
        )
    }

    #[cfg(test)]
    pub(super) fn set_test_trace(&mut self, trace: bool) {
        self.trace = trace;
    }

    /// Maintenance shares the existing supervisor tick and preserves public source projection.
    pub(super) async fn supervise(
        mut self,
        mut task: tokio::task::JoinHandle<()>,
        weak_files: mpsc::WeakSender<Command>,
        mut shutdown: watch::Receiver<bool>,
        status: watch::Sender<SynchronizationStatus>,
        finished: watch::Sender<bool>,
    ) {
        let mut lookup_promotion = tokio::time::interval(Duration::from_millis(100));
        lookup_promotion.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut next_sample = tokio::time::Instant::now();
        let mut stopping = false;
        let queue_depth = || {
            weak_files
                .upgrade()
                .map(|sender| sender.max_capacity() - sender.capacity())
        };
        let outcome = loop {
            tokio::select! {
                biased;
                result = &mut task => break result,
                _ = shutdown.changed(), if !stopping => {
                    stopping = true;
                    let state = status.borrow().state;
                    self.publish(Lifecycle::Stopping, queue_depth(), state);
                }
                _ = self.coordinator.ready.notified() => {
                    if !stopping {
                        let state = status.borrow().state;
                    self.publish(Lifecycle::Active, queue_depth(), state);
                    }
                }
                Some(request) = self.publication_requests.recv() => {
                    let lifecycle = if stopping {
                        Lifecycle::Stopping
                    } else if self.coordinator.is_ready() {
                        Lifecycle::Active
                    } else {
                        Lifecycle::Starting
                    };
                    self.publish(lifecycle, queue_depth(), status.borrow().state);
                    let _ = request.send(());
                }
                _ = lookup_promotion.tick() => {
                    self.inventory.promote_slow_lookups();
                    self.analyzer.publish_pending();
                    let now = tokio::time::Instant::now();
                    if now >= next_sample {
                        next_sample += crate::activity::INTERVAL;
                        if next_sample <= now {
                            next_sample = now + crate::activity::INTERVAL;
                        }
                        let lifecycle = if stopping {
                            Lifecycle::Stopping
                        } else if self.coordinator.is_ready() {
                            Lifecycle::Active
                        } else {
                            Lifecycle::Starting
                        };
                        let state = status.borrow().state;
                        self.publish(lifecycle, queue_depth(), state);
                    }
                },
                _ = self.detectors.changed() => {
                    let activity_inbox = &self.detectors;
                    if activity_inbox.has_scan_changes() {
                        status.send_if_modified(|status| {
                            !matches!(status.state, SynchronizationState::Stopped | SynchronizationState::Failed)
                                && status.account_id == activity_inbox.scope().account
                                && activity_inbox.project(&mut status.work)
                        });
                    }
                    activity_inbox.flush_diagnostics();
                }
                _ = self.operations.changed() => self.operations.consume(),
                _ = self.inventory.changed() => self.inventory.consume(),
                _ = self.analyzer.changed() => self.analyzer.consume(),
            }
        };
        self.analyzer.close();
        self.analyzer.consume();
        self.operations.close();
        self.operations.consume();
        self.inventory.close();
        self.inventory.consume();
        self.detectors.close();
        self.detectors.flush_diagnostics();
        if outcome.is_err() {
            let mut failure = status.borrow().clone();
            failure.state = SynchronizationState::Failed;
            failure.activity = SynchronizationActivity::None;
            failure.verification = None;
            failure.work = SynchronizationWork::default();
            failure.pending = None;
            failure.issue = Some(issue(SynchronizationIssueKind::WorkerFailed, false));
            failure.updated_at = timestamp();
            status.send_replace(failure);
        }
        let state = status.borrow().state;
        self.publish(Lifecycle::Closed, None, state);
        finished.send_replace(true);
    }

    pub(super) fn publish(
        &mut self,
        lifecycle: Lifecycle,
        queued_commands: Option<usize>,
        status: SynchronizationState,
    ) {
        let previous = &self.latest;
        let work = self.coordinator.frame.lock().unwrap().clone();
        let AuditState {
            running: audit_running,
            failed: audit_failed,
            evidence: audit,
        } = self.coordinator.audit.lock().unwrap().clone();
        let horizon = self.coordinator.capture_revision();
        let epoch = self.coordinator.epoch.load(Ordering::SeqCst);
        let (coordination, journal_revision, recent, results, overwritten) = {
            let journal = self.coordinator.journal.lock().unwrap();
            let recent = if journal.revision == previous.journal_revision {
                previous.recent.clone()
            } else {
                Arc::from(journal.recent.snapshot())
            };
            (
                journal
                    .current
                    .values()
                    .find(|c| c.dispatch.is_some())
                    .or_else(|| journal.current.values().next())
                    .cloned(),
                journal.revision,
                recent,
                if journal.revision == previous.journal_revision {
                    previous.results.clone()
                } else {
                    Arc::from(journal.results.snapshot())
                },
                journal.overwritten,
            )
        };
        let detectors = read_source(
            &previous.detectors,
            self.detectors
                .snapshot_if_changed(previous.detectors.value.revision),
        );
        let operations = read_source(
            &previous.operations,
            self.operations.snapshot_if_changed(
                previous
                    .operations
                    .value
                    .as_ref()
                    .map(|snapshot| snapshot.revision),
            ),
        );
        let inventory = read_source(
            &previous.inventory,
            self.inventory
                .snapshot_if_changed(&previous.inventory.value),
        );
        let analyzer = read_source(
            &previous.analyzer,
            self.analyzer
                .snapshot_if_changed(previous.analyzer.value.revision),
        );
        let state = if status == SynchronizationState::Failed {
            if work
                .source_issues
                .values()
                .flatten()
                .any(|issue| is_failure(issue.kind))
            {
                FunctionalState::Unavailable
            } else {
                FunctionalState::Failed
            }
        } else if status == SynchronizationState::Stopped || lifecycle == Lifecycle::Closed {
            FunctionalState::Interrupted
        } else if work.awaiting_refresh {
            FunctionalState::VerificationPending
        } else if queued_commands.is_some_and(|count| count > 0)
            || work.blocked_count > 0
            || work.recovery_required
            || work.plan.is_some()
        {
            FunctionalState::WorkPending
        } else {
            FunctionalState::ConvergenceNotEstablished
        };
        let progress = if lifecycle == Lifecycle::Closed {
            ProgressCoverage::Unavailable
        } else if work.plan.is_some()
            || detectors.value.has_progress()
            || operations.value.as_ref().is_some_and(|snapshot| {
                snapshot
                    .current
                    .iter()
                    .any(|activity| activity.progress.is_some())
            })
            || inventory
                .value
                .current
                .iter()
                .any(|activity| activity.progress.is_some())
        {
            ProgressCoverage::PartiallyKnown
        } else {
            ProgressCoverage::Indeterminate
        };
        if lifecycle == previous.lifecycle
            && state == previous.state
            && queued_commands == previous.queued_commands
            && horizon == previous.horizon
            && epoch == previous.epoch
            && audit_running == previous.audit_running
            && audit_failed == previous.audit_failed
            && journal_revision == previous.journal_revision
            && match (&audit, &previous.audit) {
                (Some(current), Some(previous)) => Arc::ptr_eq(current, previous),
                (None, None) => true,
                _ => false,
            }
            && Arc::ptr_eq(&work, &previous.work)
            && Arc::ptr_eq(&detectors, &previous.detectors)
            && Arc::ptr_eq(&operations, &previous.operations)
            && Arc::ptr_eq(&inventory, &previous.inventory)
            && Arc::ptr_eq(&analyzer, &previous.analyzer)
        {
            return;
        }
        let snapshot = Arc::new(RootSnapshot {
            scope: previous.scope.clone(),
            session: previous.session,
            revision: previous.revision + 1,
            at: Instant::now(),
            lifecycle,
            state,
            progress,
            queued_commands,
            coordination,
            journal_revision,
            recent,
            results,
            audit,
            audit_running,
            audit_failed,
            horizon,
            epoch,
            overwritten,
            work,
            detectors,
            operations,
            inventory,
            analyzer,
        });
        let publication = self.coordinator.publication.lock().unwrap();
        self.latest = snapshot.clone();
        self.sender.send_replace(snapshot.clone());
        if let Some(publish) = publication.as_ref() {
            publish(snapshot.clone());
        }
        drop(publication);
        if self.trace {
            static WRITER: DiagnosticWriter = DiagnosticWriter::new();
            WRITER.spawn(move || {
                eprintln!("drivesync-orchestrator session={} revision={} lifecycle={:?} state={:?} phase={:?} queued={:?} blocked={} refresh={} overwritten={}",
                    snapshot.session, snapshot.revision, snapshot.lifecycle, snapshot.state,
                    snapshot.coordination.as_ref().map(|activity| activity.phase), snapshot.queued_commands,
                    snapshot.work.blocked_count, snapshot.work.awaiting_refresh, snapshot.overwritten);
            }, || {});
        }
    }
}

fn observed<T>(observed: Instant, value: T) -> Arc<Observed<T>> {
    Arc::new(Observed { observed, value })
}

fn read_source<T>(previous: &Arc<Observed<T>>, next: Option<T>) -> Arc<Observed<T>> {
    next.map_or_else(|| previous.clone(), |value| observed(Instant::now(), value))
}
