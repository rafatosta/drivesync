//! Account/root-scoped aggregates for synchronous analysis.

use super::{
    analyze, AttributeName, ChangeStatus, Decision, DecisionStatus, ExecutionStatus,
    ValidationCheckStatus,
};
use crate::{
    activity::{
        ActivityContext, ActivityId, ActivityModule, ActivityReference, ActivityReporter,
        CorrelationReference, DiagnosticWriter, Scope, INTERVAL,
    },
    detectors::File,
    models::{Evidence, FileKind, ObservationOrigin, OperationAction},
    synchronization::SynchronizationItem,
};
use std::{
    collections::BTreeMap,
    io::Write,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const ACTIVE_LIMIT: usize = 8;
/// Inclusive upper bounds, in microseconds. The final bucket is unbounded.
pub(in crate::orchestrator) const LATENCY_BOUNDS_US: [u128; 8] =
    [1, 5, 10, 25, 100, 500, 2_000, 10_000];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::orchestrator) enum Reason {
    Inventory,
    StaleRemote,
    PendingOperation,
    LocalPresence,
    RemotePresence,
    BaselineComparison,
    ConcurrentEdits,
    NoSafePlan,
    InitialAssociation,
    Identity,
    RemoteVersion,
    IncompleteCoverage,
    RemoteKind,
    DestinationOrParent,
    ProjectionEvidence,
    Parent,
    TrashAuthorization,
    TrashTree,
    TrashSafety,
    TrashCapability,
    ExecutionPrecondition,
    ConflictChoice,
    InitialCollision,
    PriorConflict,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::orchestrator) enum ConflictDimension {
    Name,
    Content,
    Parent,
    Kind,
    TrashOrExistence,
    Existence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::orchestrator) enum Side {
    Local,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::orchestrator) enum Check {
    Scope,
    InventoryLookup,
    BaselineSide,
    InventoryIdentity,
    LocalIdentity,
    RemoteIdentity,
    LocalAvailability,
    RemoteAvailability,
    LocalPath,
    RemoteVersion,
    Capability,
    CapabilityDenied,
    CapabilityUnsupported,
    UnsupportedOperation,
    Other,
}

fn validation_check(code: &str) -> Check {
    match code {
        "identity.scope" => Check::Scope,
        "inventory.lookup" => Check::InventoryLookup,
        "baseline.missing_side" => Check::BaselineSide,
        "identity.inventory_item_mismatch" => Check::InventoryIdentity,
        "identity.local_mismatch" => Check::LocalIdentity,
        "identity.remote_mismatch" => Check::RemoteIdentity,
        _ => Check::Other,
    }
}

fn execution_check(code: &str) -> Check {
    match code {
        "local.available" => Check::LocalAvailability,
        "remote.available" => Check::RemoteAvailability,
        "local.path" => Check::LocalPath,
        "local.identity" => Check::LocalIdentity,
        "remote.identity" => Check::RemoteIdentity,
        "remote.version" => Check::RemoteVersion,
        "operation.unsupported" => Check::UnsupportedOperation,
        "remote.download_capability" | "remote.capability" | "local.capability" => {
            Check::Capability
        }
        code if code.ends_with("_denied") => Check::CapabilityDenied,
        code if code.ends_with("_unsupported") => Check::CapabilityUnsupported,
        _ => Check::Other,
    }
}

fn validation_reason(code: &str) -> Reason {
    match code {
        "inventory.lookup" => Reason::Inventory,
        "observation.remote_regression" => Reason::StaleRemote,
        "operation.pending" => Reason::PendingOperation,
        "observation.local_absence" => Reason::LocalPresence,
        "observation.remote_absence" => Reason::RemotePresence,
        "inventory.prior_conflict" => Reason::PriorConflict,
        "identity.local_mismatch" | "identity.remote_mismatch" => Reason::Identity,
        _ => Reason::Other,
    }
}

fn increment<K: Ord>(counts: &mut BTreeMap<K, u64>, key: K) {
    let count = counts.entry(key).or_default();
    *count = count.saturating_add(1);
}

/// Cumulative values for one Analyzer session. Distributions have typed, finite keys.
#[derive(Clone, Default)]
pub(in crate::orchestrator) struct Totals {
    pub(in crate::orchestrator) started: u64,
    pub(in crate::orchestrator) completed: u64,
    pub(in crate::orchestrator) interrupted: u64,
    pub(in crate::orchestrator) in_progress: u64,
    pub(in crate::orchestrator) plans: u64,
    pub(in crate::orchestrator) omitted: u64,
    pub(in crate::orchestrator) decisions: BTreeMap<DecisionStatus, u64>,
    pub(in crate::orchestrator) defer_reasons: BTreeMap<Reason, u64>,
    pub(in crate::orchestrator) conflict_reasons: BTreeMap<Reason, u64>,
    pub(in crate::orchestrator) conflict_dimensions: BTreeMap<ConflictDimension, u64>,
    pub(in crate::orchestrator) indeterminate: BTreeMap<(Side, AttributeName), u64>,
    pub(in crate::orchestrator) inconsistencies: BTreeMap<Check, u64>,
    pub(in crate::orchestrator) unmet_preconditions: BTreeMap<Check, u64>,
    pub(in crate::orchestrator) determined: BTreeMap<OperationAction, u64>,
    pub(in crate::orchestrator) duration: Duration,
    pub(in crate::orchestrator) max_duration: Duration,
    pub(in crate::orchestrator) latency: [u64; LATENCY_BOUNDS_US.len() + 1],
}

impl Totals {
    /// Record only facts already emitted by the decision. An analysis contributes once per
    /// decision, once per indeterminate side/attribute, and once per returned operation.
    fn record(&mut self, decision: &Decision, elapsed: Duration) -> Option<Reason> {
        self.completed = self.completed.saturating_add(1);
        self.duration = self.duration.saturating_add(elapsed);
        self.max_duration = self.max_duration.max(elapsed);
        let bucket = LATENCY_BOUNDS_US.partition_point(|bound| elapsed.as_nanos() > bound * 1_000);
        self.latency[bucket] = self.latency[bucket].saturating_add(1);
        increment(&mut self.decisions, decision.status);

        for (&attribute, pair) in &decision.changeset.attributes {
            for (side, evidence) in [(Side::Local, &pair.local), (Side::Remote, &pair.remote)] {
                if evidence.status == ChangeStatus::Indeterminate {
                    increment(&mut self.indeterminate, (side, attribute));
                }
            }
        }
        for check in &decision.validation.checks {
            if check.status == ValidationCheckStatus::InvalidInput {
                increment(&mut self.inconsistencies, validation_check(&check.code));
            }
        }
        for check in &decision.execution.checks {
            if !check.ok {
                increment(&mut self.unmet_preconditions, execution_check(&check.code));
            }
        }
        for operation in &decision.operations {
            increment(&mut self.determined, operation.action);
        }
        if !decision.operations.is_empty() {
            self.plans = self.plans.saturating_add(1);
        }

        let (status, reasons) = match decision.status {
            DecisionStatus::Defer => (ValidationCheckStatus::Defer, &mut self.defer_reasons),
            DecisionStatus::Conflict => {
                (ValidationCheckStatus::Conflict, &mut self.conflict_reasons)
            }
            _ => return None,
        };
        let cause = decision.cause.or_else(|| {
            decision
                .validation
                .checks
                .iter()
                .rev()
                .find(|check| check.status == status)
                .map(|check| validation_reason(&check.code))
        });
        let cause = cause
            .or_else(|| {
                (!decision.conflict_dimensions.is_empty()).then_some(Reason::ConcurrentEdits)
            })
            .or_else(|| {
                (!decision.execution.checks.is_empty()).then_some(Reason::ExecutionPrecondition)
            })
            .unwrap_or(Reason::Other);
        increment(reasons, cause);
        for &dimension in &decision.conflict_dimensions {
            increment(&mut self.conflict_dimensions, dimension);
        }
        Some(cause)
    }
}

/// Metadata from the supplied File, held only for tracked current work and the last completion.
pub(in crate::orchestrator) struct Item {
    pub(in crate::orchestrator) display: SynchronizationItem,
    pub(in crate::orchestrator) kind: Option<FileKind>,
    pub(in crate::orchestrator) origin: ObservationOrigin,
}

impl Item {
    fn new(file: &File, display: SynchronizationItem) -> Self {
        let kind = match &file.local.kind {
            Evidence::Known(kind) => Some(*kind),
            _ => match &file.remote.mime_type {
                Evidence::Known(mime) if mime == "application/vnd.google-apps.folder" => {
                    Some(FileKind::Directory)
                }
                Evidence::Known(_) => Some(FileKind::Regular),
                _ => None,
            },
        };
        Self {
            display,
            kind,
            origin: file.observations.latest_origin,
        }
    }
}

/// One invocation and the compact metadata shared by the active and terminal views.
pub(in crate::orchestrator) struct Analysis {
    pub(in crate::orchestrator) reference: ActivityReference,
    pub(in crate::orchestrator) context: ActivityContext,
    pub(in crate::orchestrator) item: Item,
    pub(in crate::orchestrator) started: Instant,
}

/// A terminal decision may still need intervention or fresh evidence.
#[derive(Clone)]
pub(in crate::orchestrator) struct Completion {
    pub(in crate::orchestrator) analysis: Arc<Analysis>,
    pub(in crate::orchestrator) at: Instant,
    pub(in crate::orchestrator) status: DecisionStatus,
    pub(in crate::orchestrator) execution: ExecutionStatus,
    pub(in crate::orchestrator) reason: Option<Reason>,
    pub(in crate::orchestrator) completed_count: u64,
    pub(in crate::orchestrator) duration: Duration,
}

impl Completion {
    pub(in crate::orchestrator) fn correlation(&self) -> CorrelationReference {
        CorrelationReference(self.analysis.reference.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::orchestrator) enum State {
    Idle,
    Running,
    Closed,
}

/// Pull view ordered by revision within one session. Notifications may coalesce.
#[derive(Clone)]
pub(in crate::orchestrator) struct Snapshot {
    pub(in crate::orchestrator) scope: Scope,
    pub(in crate::orchestrator) session: u64,
    pub(in crate::orchestrator) state: State,
    pub(in crate::orchestrator) revision: u64,
    pub(in crate::orchestrator) at: Instant,
    pub(in crate::orchestrator) current: Vec<Arc<Analysis>>,
    pub(in crate::orchestrator) last: Option<Completion>,
    pub(in crate::orchestrator) last_interrupted: Option<(ActivityReference, Instant)>,
    pub(in crate::orchestrator) last_defer: Option<Reason>,
    pub(in crate::orchestrator) totals: Totals,
    pub(in crate::orchestrator) publications: u64,
    pub(in crate::orchestrator) coalesced: u64,
    opened: Instant,
}

impl Snapshot {
    /// Mean completion rate since the session opened, including idle time.
    pub(in crate::orchestrator) fn rate(&self) -> f64 {
        let seconds = (self.at - self.opened).as_secs_f64();
        if seconds == 0.0 {
            0.0
        } else {
            self.totals.completed as f64 / seconds
        }
    }
}

struct Latest {
    snapshot: Snapshot,
    published_revision: u64,
    published_at: Instant,
    diagnostic_revision: u64,
}

struct Channel {
    latest: Mutex<Latest>,
    reporter: ActivityReporter,
    changed: Notify,
    trace: bool,
}

#[derive(Clone)]
pub(in crate::orchestrator) struct ActivityInbox(Arc<Channel>);

impl ActivityInbox {
    pub(in crate::orchestrator) fn new(scope: Scope) -> Self {
        Self::with_trace(
            scope,
            std::env::var_os("DRIVESYNC_TRACE_ANALYZER").is_some_and(|value| value == "1"),
        )
    }

    fn with_trace(scope: Scope, trace: bool) -> Self {
        static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);
        let now = Instant::now();
        Self(Arc::new(Channel {
            latest: Mutex::new(Latest {
                snapshot: Snapshot {
                    scope,
                    session: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
                    state: State::Idle,
                    revision: 0,
                    at: now,
                    current: Vec::with_capacity(ACTIVE_LIMIT),
                    last: None,
                    last_interrupted: None,
                    last_defer: None,
                    totals: Totals::default(),
                    publications: 0,
                    coalesced: 0,
                    opened: now,
                },
                published_revision: 0,
                published_at: now,
                diagnostic_revision: 0,
            }),
            reporter: ActivityReporter::default(),
            changed: Notify::new(),
            trace,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Latest> {
        self.0
            .latest
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(in crate::orchestrator) fn snapshot(&self) -> Snapshot {
        self.lock().snapshot.clone()
    }

    pub(in crate::orchestrator) async fn changed(&self) {
        self.0.changed.notified().await;
    }

    /// Observe the existing synchronous entry point, returning its unchanged decision.
    pub(in crate::orchestrator) fn analyze(
        &self,
        file: &File,
        item: SynchronizationItem,
        context: ActivityContext,
    ) -> (Decision, Option<Completion>) {
        let analysis = self.begin(file, item, context);
        let decision = analyze(file);
        let completion = analysis.and_then(|analysis| analysis.complete(&decision));
        (decision, completion)
    }

    fn begin(
        &self,
        file: &File,
        item: SynchronizationItem,
        mut context: ActivityContext,
    ) -> Option<Guard<'_>> {
        let mut latest = self.lock();
        let snapshot = &mut latest.snapshot;
        if snapshot.state == State::Closed
            || snapshot.scope.account != file.identity.account_id
            || snapshot.scope.root != file.identity.sync_root_id
        {
            return None;
        }
        let matches_scope = |reference: &ActivityReference| {
            reference.account == snapshot.scope.account
                && reference.root.as_ref() == Some(&snapshot.scope.root)
                && (reference.module != ActivityModule::Analyzer
                    || reference.session == snapshot.session)
        };
        context.parent = context.parent.filter(matches_scope);
        context.correlation = context
            .correlation
            .filter(|reference| matches_scope(&reference.0));
        let totals = &mut snapshot.totals;
        totals.started = totals.started.saturating_add(1);
        totals.in_progress = totals.in_progress.saturating_add(1);
        let analysis = Arc::new(Analysis {
            reference: ActivityReference {
                module: ActivityModule::Analyzer,
                producer: snapshot.session,
                session: snapshot.session,
                account: snapshot.scope.account.clone(),
                root: Some(snapshot.scope.root.clone()),
                id: ActivityId(totals.started),
            },
            context,
            item: Item::new(file, item),
            started: Instant::now(),
        });
        if snapshot.current.len() < ACTIVE_LIMIT {
            snapshot.current.push(analysis.clone());
        } else {
            totals.omitted = totals.omitted.saturating_add(1);
        }
        snapshot.state = State::Running;
        self.update(&mut latest, false);
        Some(Guard {
            inbox: self,
            analysis: Some(analysis),
        })
    }

    fn update(&self, latest: &mut Latest, immediate: bool) {
        latest.snapshot.revision = latest.snapshot.revision.saturating_add(1);
        latest.snapshot.at = Instant::now();
        self.publish(latest, immediate);
    }

    fn publish(&self, latest: &mut Latest, immediate: bool) {
        if latest.published_revision != latest.snapshot.revision {
            if let Some(sample) = self.0.reporter.sample(immediate, || ()) {
                latest.published_revision = latest.snapshot.revision;
                latest.published_at = sample.at;
                latest.snapshot.publications = sample.sequence;
                self.0.changed.notify_one();
            } else {
                latest.snapshot.coalesced = latest.snapshot.coalesced.saturating_add(1);
            }
        }
    }

    /// Flush a trailing notification on the Orchestrator's existing maintenance tick.
    pub(in crate::orchestrator) fn publish_pending(&self) {
        let mut latest = self.lock();
        if latest.published_at.elapsed() >= INTERVAL {
            self.publish(&mut latest, false);
        }
    }

    pub(in crate::orchestrator) fn close(&self) {
        let mut latest = self.lock();
        let snapshot = &mut latest.snapshot;
        if snapshot.state == State::Closed {
            return;
        }
        snapshot.state = State::Closed;
        snapshot.totals.interrupted = snapshot
            .totals
            .interrupted
            .saturating_add(snapshot.totals.in_progress);
        snapshot.totals.in_progress = 0;
        if let Some(analysis) = snapshot.current.last() {
            snapshot.last_interrupted = Some((analysis.reference.clone(), Instant::now()));
        }
        snapshot.current.clear();
        self.update(&mut latest, true);
    }

    /// Report sampled aggregates off-thread. One writer bounds pending diagnostic work.
    pub(in crate::orchestrator) fn consume(&self) {
        static WRITER: DiagnosticWriter = DiagnosticWriter::new();
        if !self.0.trace {
            return;
        }
        {
            let latest = self.lock();
            if latest.diagnostic_revision == latest.published_revision {
                return;
            }
        }
        let inbox = self.clone();
        let wake = self.clone();
        WRITER.spawn(move || {
            let (session, publications, coalesced, rate, totals) = {
                let mut latest = inbox.lock();
                latest.diagnostic_revision = latest.published_revision;
                let snapshot = &latest.snapshot;
                (snapshot.session, snapshot.publications, snapshot.coalesced, snapshot.rate(), snapshot.totals.clone())
            };
            let _ = writeln!(std::io::stderr().lock(),
                "drivesync-analyzer session={session} completed={} started={} active={} interrupted={} decisions={:?} deferred={:?} conflicts={:?} dimensions={:?} indeterminate={:?} inconsistencies={:?} unmet={:?} plans={} determined={:?} duration_ns={} max_ns={} latency={:?} rate={rate:.1} publications={publications} coalesced={coalesced} omitted={}",
                totals.completed, totals.started, totals.in_progress, totals.interrupted,
                totals.decisions, totals.defer_reasons, totals.conflict_reasons, totals.conflict_dimensions,
                totals.indeterminate, totals.inconsistencies, totals.unmet_preconditions, totals.plans,
                totals.determined, totals.duration.as_nanos(), totals.max_duration.as_nanos(), totals.latency,
                totals.omitted);
        }, move || wake.0.changed.notify_one());
    }
}

struct Guard<'a> {
    inbox: &'a ActivityInbox,
    analysis: Option<Arc<Analysis>>,
}

impl Guard<'_> {
    fn complete(mut self, decision: &Decision) -> Option<Completion> {
        let finished = Instant::now();
        let analysis = self.analysis.take()?;
        let mut latest = self.inbox.lock();
        let snapshot = &mut latest.snapshot;
        if snapshot.state == State::Closed {
            return None;
        }
        retire(snapshot, analysis.reference.id);
        let duration = finished - analysis.started;
        let reason = snapshot.totals.record(decision, duration);
        if decision.status == DecisionStatus::Defer {
            snapshot.last_defer = reason;
        }
        let completion = Completion {
            analysis,
            at: Instant::now(),
            status: decision.status,
            execution: decision.execution.status,
            reason,
            completed_count: snapshot.totals.completed,
            duration,
        };
        snapshot.last = Some(completion.clone());
        self.inbox.update(&mut latest, false);
        Some(completion)
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let Some(analysis) = self.analysis.take() else {
            return;
        };
        let mut latest = self.inbox.lock();
        let snapshot = &mut latest.snapshot;
        if snapshot.state != State::Closed {
            retire(snapshot, analysis.reference.id);
            snapshot.totals.interrupted = snapshot.totals.interrupted.saturating_add(1);
            snapshot.last_interrupted = Some((analysis.reference.clone(), Instant::now()));
            self.inbox.update(&mut latest, false);
        }
    }
}

fn retire(snapshot: &mut Snapshot, id: ActivityId) {
    snapshot
        .current
        .retain(|analysis| analysis.reference.id != id);
    snapshot.totals.in_progress -= 1;
    if snapshot.totals.in_progress == 0 {
        snapshot.state = State::Idle;
    }
}

#[cfg(test)]
mod tests;
