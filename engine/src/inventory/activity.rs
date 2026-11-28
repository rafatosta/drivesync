//! Account and root scoped reporting for Inventory work.

use crate::{
    activity::{
        ActivityContext, ActivityId, ActivityModule, ActivityReference, CorrelationReference,
        DiagnosticWriter, Recent,
    },
    models::{AccountId, SyncRootId},
};
use std::{
    io::Write,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const ACTIVE_LIMIT: usize = 128;
const UPDATE_LIMIT: usize = 256;
const LOOKUP_LIMIT: usize = 128;
const SLOW_LOOKUP_THRESHOLD: Duration = Duration::from_millis(200);
const LOOKUP_NOTIFICATION_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Initialization,
    Detectors,
    Operations,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Open,
    Access,
    Lookup,
    Enumerate,
    Write(Persistence),
    Lease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Persistence {
    Identity,
    Baseline,
    PendingOperation,
    RecoveryCheckpoint,
    RecoveryAssessment,
    OperationEffect,
    OperationConfirmation,
    OperationFailure,
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LookupOutcome {
    Found,
    NotFound,
    Rejected,
    Unavailable,
    SqliteFailure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SqliteFailure {
    Busy(i32),
    Locked(i32),
    Other(i32),
}

impl SqliteFailure {
    pub(crate) fn classify(error: &rusqlite::Error) -> Option<Self> {
        let rusqlite::Error::SqliteFailure(code, _) = error else {
            return None;
        };
        Some(match code.code {
            rusqlite::ErrorCode::DatabaseBusy => Self::Busy(code.extended_code),
            rusqlite::ErrorCode::DatabaseLocked => Self::Locked(code.extended_code),
            _ => Self::Other(code.extended_code),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum Phase {
    OpenStorage,
    Prepare,
    Acquire,
    Access,
    Query,
    ReadRecords,
    Validate,
    Transaction,
    Apply,
    Commit,
    Rollback,
    Lease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum State {
    Running,
    WaitingForMutex,
    Complete,
    NotFound,
    Rejected,
    Unavailable,
    Failed,
    RolledBack,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Progress {
    pub processed: u64,
    pub total: Option<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct Activity {
    pub id: ActivityId,
    pub identity: ActivityReference,
    pub parent: Option<ActivityReference>,
    pub correlation: Option<CorrelationReference>,
    pub sqlite_failure: Option<SqliteFailure>,
    pub origin: Origin,
    pub kind: Kind,
    pub phase: Phase,
    pub state: State,
    pub progress: Option<Progress>,
    pub sequence: u64,
    published_order: u64,
    pub started: Instant,
    pub phase_started: Instant,
    pub transition: u64,
    pub updated: Instant,
}

#[derive(Debug, Clone)]
pub(crate) struct Scope {
    pub account: AccountId,
    pub root: Option<SyncRootId>,
}

struct Latest {
    closed: bool,
    next: u64,
    active: Vec<Activity>,
    updates: Recent<Activity>,
    omitted: u64,
    overwritten: u64,
    lookups: LookupSummary,
    lookups_notified_at: Option<Instant>,
    next_update: u64,
    diagnostic_cursor: u64,
    diagnostic_omitted: u64,
    diagnostic_overwritten: u64,
    diagnostic_lookups: LookupSummary,
    next_lookup: u64,
    lookups_in_flight: Vec<LookupFlight>,
}

struct LookupFlight {
    token: u64,
    origin: Origin,
    started: Instant,
    activity: Option<ActivityId>,
    context: Option<ActivityContext>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LookupSummary {
    pub total: u64,
    pub found: u64,
    pub not_found: u64,
    pub rejected: u64,
    pub unavailable: u64,
    pub sqlite_busy: u64,
    pub sqlite_locked: u64,
    pub sqlite_other: u64,
}

impl LookupSummary {
    fn record(&mut self, outcome: LookupOutcome, failure: Option<SqliteFailure>) {
        self.total = self.total.saturating_add(1);
        let count = match outcome {
            LookupOutcome::Found => Some(&mut self.found),
            LookupOutcome::NotFound => Some(&mut self.not_found),
            LookupOutcome::Rejected => Some(&mut self.rejected),
            LookupOutcome::Unavailable => Some(&mut self.unavailable),
            LookupOutcome::SqliteFailure => None,
        };
        if let Some(count) = count {
            *count = count.saturating_add(1);
        }
        if let Some(failure) = failure {
            let count = match failure {
                SqliteFailure::Busy(_) => &mut self.sqlite_busy,
                SqliteFailure::Locked(_) => &mut self.sqlite_locked,
                SqliteFailure::Other(_) => &mut self.sqlite_other,
            };
            *count = count.saturating_add(1);
        }
    }
}

impl Latest {
    fn publish(&mut self, mut activity: Activity) {
        self.next_update = self.next_update.saturating_add(1);
        activity.published_order = self.next_update;
        let overwritten = self.updates.push(activity);
        self.overwritten = self.overwritten.saturating_add(u64::from(overwritten));
    }
}

struct Channel {
    scope: Arc<Scope>,
    label: u64,
    trace: bool,
    latest: Mutex<Latest>,
    changed: Notify,
}

/// Coherent Inventory view at one local publication boundary.
pub(crate) struct ActivitySnapshot {
    pub(crate) session: u64,
    pub(crate) revision: u64,
    pub(crate) closed: bool,
    pub(crate) current: Vec<Activity>,
    pub(crate) recent: Vec<Activity>,
    pub(crate) lookups: LookupSummary,
    pub(crate) omitted: u64,
    pub(crate) overwritten: u64,
}

#[derive(Clone)]
pub(crate) struct ActivityInbox(Arc<Channel>);

impl ActivityInbox {
    pub(crate) fn snapshot(&self) -> ActivitySnapshot {
        self.read_snapshot(None).expect("initial snapshot")
    }

    pub(crate) fn snapshot_if_changed(
        &self,
        previous: &ActivitySnapshot,
    ) -> Option<ActivitySnapshot> {
        self.read_snapshot(Some(previous))
    }

    fn read_snapshot(&self, previous: Option<&ActivitySnapshot>) -> Option<ActivitySnapshot> {
        let latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        let revision = latest
            .next_update
            .saturating_add(latest.lookups.total)
            .saturating_add(latest.omitted)
            .saturating_add(u64::from(latest.closed));
        if previous.is_some_and(|previous| previous.revision == revision) {
            return None;
        }
        Some(ActivitySnapshot {
            session: self.0.label,
            revision,
            closed: latest.closed,
            current: latest.active.clone(),
            recent: latest
                .updates
                .snapshot()
                .into_iter()
                .filter(|record| !matches!(record.state, State::Running | State::WaitingForMutex))
                .collect(),
            lookups: latest.lookups,
            omitted: latest.omitted,
            overwritten: latest.overwritten,
        })
    }

    pub(crate) fn new(scope: Scope) -> Self {
        static NEXT_SCOPE: AtomicU64 = AtomicU64::new(1);
        Self(Arc::new(Channel {
            scope: Arc::new(scope),
            label: NEXT_SCOPE.fetch_add(1, Ordering::Relaxed),
            trace: std::env::var_os("DRIVESYNC_TRACE_INVENTORY").is_some_and(|value| value == "1"),
            latest: Mutex::new(Latest {
                closed: false,
                next: 0,
                active: Vec::new(),
                updates: Recent::new(UPDATE_LIMIT),
                omitted: 0,
                overwritten: 0,
                lookups: LookupSummary::default(),
                lookups_notified_at: None,
                next_update: 0,
                diagnostic_cursor: 0,
                diagnostic_omitted: 0,
                diagnostic_overwritten: 0,
                diagnostic_lookups: LookupSummary::default(),
                next_lookup: 0,
                lookups_in_flight: Vec::with_capacity(LOOKUP_LIMIT),
            }),
            changed: Notify::new(),
        }))
    }

    pub(crate) fn scope(&self) -> &Scope {
        &self.0.scope
    }

    pub(crate) async fn changed(&self) {
        self.0.changed.notified().await;
    }

    pub(crate) fn current(&self) -> Vec<Activity> {
        self.0
            .latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .clone()
    }

    pub(crate) fn recent(&self) -> Vec<Activity> {
        self.0
            .latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .updates
            .snapshot()
    }

    pub(crate) fn lookup_summary(&self) -> LookupSummary {
        let latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        latest.lookups
    }

    pub(crate) fn close(&self) {
        let mut latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        latest.closed = true;
        latest.lookups_in_flight.clear();
        let active = std::mem::take(&mut latest.active);
        for mut activity in active {
            activity.state = State::Cancelled;
            activity.sequence = activity.sequence.saturating_add(1);
            activity.updated = Instant::now();
            latest.publish(activity);
        }
        drop(latest);
        self.0.changed.notify_one();
    }

    pub(crate) fn consume(&self) {
        if !self.0.trace {
            return;
        }
        static WRITER: DiagnosticWriter = DiagnosticWriter::new();
        let channel = self.0.clone();
        let wake = self.0.clone();
        WRITER.spawn(move || channel.flush(), move || wake.changed.notify_one());
    }

    fn begin(&self, origin: Origin, kind: Kind, phase: Phase) -> Option<Guard> {
        self.begin_at(origin, kind, phase, State::Running, Instant::now(), None)
    }

    fn begin_with_context(
        &self,
        origin: Origin,
        kind: Kind,
        phase: Phase,
        context: Option<&ActivityContext>,
    ) -> Option<Guard> {
        self.begin_at(origin, kind, phase, State::Running, Instant::now(), context)
    }

    fn begin_at(
        &self,
        origin: Origin,
        kind: Kind,
        phase: Phase,
        state: State,
        started: Instant,
        context: Option<&ActivityContext>,
    ) -> Option<Guard> {
        let mut latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.closed || latest.active.len() >= ACTIVE_LIMIT {
            latest.omitted = latest.omitted.saturating_add(1);
            return None;
        }
        let now = Instant::now();
        let Some(next) = latest.next.checked_add(1) else {
            latest.omitted = latest.omitted.saturating_add(1);
            return None;
        };
        let id = ActivityId(next);
        latest.next = next;
        let parent = context
            .and_then(|context| context.parent.as_ref())
            .filter(|reference| self.compatible(reference));
        let correlation = context
            .and_then(|context| context.correlation.as_ref())
            .filter(|reference| self.compatible(&reference.0));
        let activity = Activity {
            id,
            identity: self.identity(id),
            parent: parent.cloned(),
            correlation: correlation.cloned(),
            sqlite_failure: None,
            origin,
            kind,
            phase,
            state,
            progress: None,
            sequence: 0,
            published_order: 0,
            started,
            phase_started: started,
            transition: 0,
            updated: now,
        };
        latest.active.push(activity.clone());
        latest.publish(activity);
        drop(latest);
        self.0.changed.notify_one();
        Some(Guard {
            inbox: self.clone(),
            id,
            phase,
            reporter: crate::activity::ActivityReporter::default(),
            closed: false,
        })
    }

    fn compatible(&self, reference: &ActivityReference) -> bool {
        reference.account == self.0.scope.account && reference.root == self.0.scope.root
    }

    fn identity(&self, id: ActivityId) -> ActivityReference {
        ActivityReference {
            module: ActivityModule::Inventory,
            producer: self.0.label,
            session: self.0.label,
            account: self.0.scope.account.clone(),
            root: self.0.scope.root.clone(),
            id,
        }
    }

    pub(crate) fn open(&self, origin: Origin) -> Option<Guard> {
        self.begin(origin, Kind::Open, Phase::OpenStorage)
    }
    pub(crate) fn enumerate(
        &self,
        origin: Origin,
        context: Option<&ActivityContext>,
    ) -> Option<Guard> {
        self.begin_with_context(origin, Kind::Enumerate, Phase::ReadRecords, context)
    }
    pub(crate) fn write(
        &self,
        origin: Origin,
        persistence: Persistence,
        context: Option<&ActivityContext>,
    ) -> Option<Guard> {
        self.begin_with_context(origin, Kind::Write(persistence), Phase::Validate, context)
    }
    pub(crate) fn lease(&self, origin: Origin, context: Option<&ActivityContext>) -> Option<Guard> {
        self.begin_with_context(origin, Kind::Lease, Phase::Acquire, context)
    }

    pub(crate) fn begin_lookup(&self, origin: Origin) -> Option<LookupGuard> {
        self.begin_lookup_at(origin, Instant::now(), None)
    }

    pub(crate) fn begin_lookup_with_context(
        &self,
        origin: Origin,
        context: Option<&ActivityContext>,
    ) -> Option<LookupGuard> {
        self.begin_lookup_at(origin, Instant::now(), context)
    }

    fn begin_lookup_at(
        &self,
        origin: Origin,
        started: Instant,
        context: Option<&ActivityContext>,
    ) -> Option<LookupGuard> {
        let mut latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.closed || latest.lookups_in_flight.len() >= LOOKUP_LIMIT {
            latest.omitted = latest.omitted.saturating_add(1);
            return None;
        }
        let Some(token) = latest.next_lookup.checked_add(1) else {
            latest.omitted = latest.omitted.saturating_add(1);
            return None;
        };
        latest.next_lookup = token;
        latest.lookups_in_flight.push(LookupFlight {
            token,
            origin,
            started,
            activity: None,
            context: context.cloned(),
        });
        Some(LookupGuard {
            inbox: self.clone(),
            token,
            finished: false,
        })
    }

    pub(crate) fn record_lookup(&self, outcome: LookupOutcome) {
        self.finish_lookup(None, outcome, None);
    }

    pub(crate) fn record_lookup_failure(&self, failure: SqliteFailure) {
        self.finish_lookup(None, LookupOutcome::SqliteFailure, Some(failure));
    }

    pub(crate) fn promote_slow_lookups(&self) {
        let mut latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.closed {
            return;
        }
        let now = Instant::now();
        let mut promoted = false;
        for index in 0..latest.lookups_in_flight.len() {
            if latest.active.len() >= ACTIVE_LIMIT {
                break;
            }
            let (origin, started, activity_id, context) = {
                let flight = &latest.lookups_in_flight[index];
                (
                    flight.origin,
                    flight.started,
                    flight.activity,
                    flight.context.clone(),
                )
            };
            if activity_id.is_some()
                || now.saturating_duration_since(started) < SLOW_LOOKUP_THRESHOLD
            {
                continue;
            }
            let Some(next) = latest.next.checked_add(1) else {
                latest.omitted = latest.omitted.saturating_add(1);
                break;
            };
            latest.next = next;
            let activity = Activity {
                id: ActivityId(next),
                identity: self.identity(ActivityId(next)),
                parent: context
                    .as_ref()
                    .and_then(|context| context.parent.as_ref())
                    .filter(|reference| self.compatible(reference))
                    .cloned(),
                sqlite_failure: None,
                correlation: context
                    .as_ref()
                    .and_then(|context| context.correlation.as_ref())
                    .filter(|reference| self.compatible(&reference.0))
                    .cloned(),
                origin,
                kind: Kind::Lookup,
                phase: Phase::Query,
                state: State::Running,
                progress: None,
                sequence: 0,
                published_order: 0,
                phase_started: started,
                transition: 0,
                started,
                updated: now,
            };
            latest.lookups_in_flight[index].activity = Some(activity.id);
            latest.active.push(activity.clone());
            latest.publish(activity);
            promoted = true;
        }
        drop(latest);
        if promoted {
            self.0.changed.notify_one();
        }
    }

    fn finish_lookup(
        &self,
        token: Option<u64>,
        outcome: LookupOutcome,
        failure: Option<SqliteFailure>,
    ) {
        let mut latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        latest.lookups.record(outcome, failure);
        let flight = token.and_then(|token| {
            latest
                .lookups_in_flight
                .iter()
                .position(|flight| flight.token == token)
                .map(|index| latest.lookups_in_flight.remove(index))
        });
        let now = Instant::now();
        let notify_summary = latest
            .lookups_notified_at
            .is_none_or(|last| now.saturating_duration_since(last) >= LOOKUP_NOTIFICATION_INTERVAL);
        if notify_summary {
            latest.lookups_notified_at = Some(now);
        }
        if let Some(activity_id) = flight.and_then(|flight| flight.activity) {
            finish_locked(
                &mut latest,
                activity_id,
                match outcome {
                    LookupOutcome::Found => State::Complete,
                    LookupOutcome::NotFound => State::NotFound,
                    LookupOutcome::Rejected => State::Rejected,
                    LookupOutcome::Unavailable | LookupOutcome::SqliteFailure => State::Unavailable,
                },
                Phase::Query,
                None,
                failure,
                now,
            );
            drop(latest);
            self.0.changed.notify_one();
        } else {
            drop(latest);
            if notify_summary {
                self.0.changed.notify_one();
            }
        }
    }

    fn cancel_lookup(&self, token: u64) {
        let mut latest = self.0.latest.lock().unwrap_or_else(|e| e.into_inner());
        let flight = latest
            .lookups_in_flight
            .iter()
            .position(|flight| flight.token == token)
            .map(|index| latest.lookups_in_flight.remove(index));
        let Some(activity_id) = flight.and_then(|flight| flight.activity) else {
            return;
        };
        finish_locked(
            &mut latest,
            activity_id,
            State::Cancelled,
            Phase::Query,
            None,
            None,
            Instant::now(),
        );
        drop(latest);
        self.0.changed.notify_one();
    }

    pub(crate) fn waiting_for_mutex(&self, origin: Origin) -> Option<Guard> {
        self.begin_at(
            origin,
            Kind::Access,
            Phase::Acquire,
            State::WaitingForMutex,
            Instant::now(),
            None,
        )
    }
}

pub(crate) struct LookupGuard {
    inbox: ActivityInbox,
    token: u64,
    finished: bool,
}

impl LookupGuard {
    pub(crate) fn finish(mut self, outcome: LookupOutcome, failure: Option<SqliteFailure>) {
        self.inbox.finish_lookup(Some(self.token), outcome, failure);
        self.finished = true;
    }
}

impl Drop for LookupGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.inbox.cancel_lookup(self.token);
        }
    }
}

fn finish_locked(
    latest: &mut Latest,
    id: ActivityId,
    state: State,
    phase: Phase,
    progress: Option<Progress>,
    sqlite_failure: Option<SqliteFailure>,
    at: Instant,
) -> bool {
    let Some(index) = latest.active.iter().position(|activity| activity.id == id) else {
        return false;
    };
    let mut activity = latest.active.remove(index);
    if activity.phase != phase {
        activity.phase_started = at;
        activity.transition += 1;
    }
    activity.phase = phase;
    activity.state = state;
    activity.progress = progress;
    activity.sqlite_failure = sqlite_failure;
    activity.sequence = activity.sequence.saturating_add(1);
    activity.updated = at;
    latest.publish(activity);
    true
}

impl Channel {
    fn finish(
        &self,
        id: ActivityId,
        state: State,
        phase: Phase,
        progress: Option<Progress>,
        failure: Option<SqliteFailure>,
    ) {
        let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        if !finish_locked(
            &mut latest,
            id,
            state,
            phase,
            progress,
            failure,
            Instant::now(),
        ) {
            return;
        }
        drop(latest);
        self.changed.notify_one();
    }

    fn update(
        &self,
        id: ActivityId,
        sample: crate::activity::Sample<(Phase, State, Option<Progress>)>,
    ) {
        let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        let Some(activity) = latest.active.iter_mut().find(|activity| activity.id == id) else {
            return;
        };
        if sample.sequence <= activity.sequence {
            return;
        }
        if activity.phase != sample.value.0 {
            activity.phase_started = sample.at;
            activity.transition += 1;
        }
        (activity.phase, activity.state, activity.progress) = sample.value;
        activity.sequence = sample.sequence;
        activity.updated = sample.at;
        let event = activity.clone();
        latest.publish(event);
        drop(latest);
        self.changed.notify_one();
    }

    fn flush(&self) {
        let (records, omitted, lookups, diagnostic_lookups, overwritten, cursor) = {
            let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
            let omitted = latest.omitted - latest.diagnostic_omitted;
            let overwritten = latest.overwritten - latest.diagnostic_overwritten;
            latest.diagnostic_omitted = latest.omitted;
            latest.diagnostic_overwritten = latest.overwritten;
            (
                latest.updates.snapshot(),
                omitted,
                latest.lookups,
                latest.diagnostic_lookups,
                overwritten,
                latest.diagnostic_cursor,
            )
        };
        let mut stderr = std::io::stderr().lock();
        let mut last_written = cursor;
        for activity in records
            .into_iter()
            .filter(|activity| activity.published_order > cursor)
        {
            let elapsed = activity.updated.saturating_duration_since(activity.started);
            let _ = writeln!(stderr, "drivesync-inventory scope={} account={:016x} root={} activity={} parent={:?} correlation={:?} origin={:?} kind={:?} phase={:?} state={:?} sqlite_failure={:?} sequence={} elapsed_ms={} progress={:?}", self.label, hash_label(&self.scope.account.0), self.scope.root.as_ref().map(|root| format!("{:016x}", hash_label(&root.0))).unwrap_or_else(|| "account".into()), activity.id.0, activity.parent, activity.correlation, activity.origin, activity.kind, activity.phase, activity.state, activity.sqlite_failure, activity.sequence, elapsed.as_millis(), activity.progress);
            last_written = last_written.max(activity.published_order);
        }
        let lookup_delta = LookupSummary {
            total: lookups.total.saturating_sub(diagnostic_lookups.total),
            found: lookups.found.saturating_sub(diagnostic_lookups.found),
            not_found: lookups
                .not_found
                .saturating_sub(diagnostic_lookups.not_found),
            rejected: lookups.rejected.saturating_sub(diagnostic_lookups.rejected),
            unavailable: lookups
                .unavailable
                .saturating_sub(diagnostic_lookups.unavailable),
            sqlite_busy: lookups
                .sqlite_busy
                .saturating_sub(diagnostic_lookups.sqlite_busy),
            sqlite_locked: lookups
                .sqlite_locked
                .saturating_sub(diagnostic_lookups.sqlite_locked),
            sqlite_other: lookups
                .sqlite_other
                .saturating_sub(diagnostic_lookups.sqlite_other),
        };
        if omitted != 0 || lookup_delta.total != 0 || overwritten != 0 {
            let _ = writeln!(
                stderr,
                "drivesync-inventory scope={} omitted={} overwritten={} lookups={} found={} not_found={} rejected={} unavailable={} sqlite_busy={} sqlite_locked={} sqlite_other={}",
                self.label, omitted, overwritten, lookup_delta.total, lookup_delta.found, lookup_delta.not_found, lookup_delta.rejected, lookup_delta.unavailable, lookup_delta.sqlite_busy, lookup_delta.sqlite_locked, lookup_delta.sqlite_other
            );
        }
        drop(stderr);
        let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        latest.diagnostic_cursor = latest.diagnostic_cursor.max(last_written);
        latest.diagnostic_lookups = lookups;
    }
}

fn hash_label(value: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub(crate) struct Guard {
    inbox: ActivityInbox,
    id: ActivityId,
    phase: Phase,
    reporter: crate::activity::ActivityReporter,
    closed: bool,
}

impl Guard {
    pub(crate) fn phase(&mut self, phase: Phase, state: State) {
        self.phase = phase;
        let sample = self.reporter.transition((phase, state, None));
        self.inbox.0.update(self.id, sample);
    }

    pub(crate) fn progress(&mut self, processed: u64, total: Option<u64>) {
        let progress = Some(Progress { processed, total });
        if let Some(sample) = self
            .reporter
            .sample(false, || (self.phase, State::Running, progress))
        {
            self.inbox.0.update(self.id, sample);
        }
    }

    pub(crate) fn finish(self, state: State) {
        self.finish_with_sqlite_failure(state, None);
    }

    pub(crate) fn finish_with_sqlite_failure(
        mut self,
        state: State,
        failure: Option<SqliteFailure>,
    ) {
        self.inbox
            .0
            .finish(self.id, state, self.phase, None, failure);
        self.closed = true;
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.closed {
            self.inbox
                .0
                .finish(self.id, State::Cancelled, self.phase, None, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inbox() -> ActivityInbox {
        ActivityInbox::new(Scope {
            account: AccountId("account-test".into()),
            root: Some(SyncRootId("root-test".into())),
        })
    }

    #[test]
    fn lifecycle_is_ordered_and_terminal_activity_is_removed() {
        let inbox = inbox();
        let mut activity = inbox.enumerate(Origin::Detectors, None).unwrap();
        activity.phase(Phase::ReadRecords, State::Running);
        activity.progress(3, Some(8));
        activity.finish(State::Complete);
        assert!(inbox.current().is_empty());
        let updates = inbox.0.latest.lock().unwrap().updates.take();
        assert!(updates.windows(2).all(|pair| pair[0].id <= pair[1].id));
        assert_eq!(updates.last().unwrap().state, State::Complete);
        assert_eq!(updates.last().unwrap().origin, Origin::Detectors);
    }

    #[test]
    fn closing_retires_active_work_and_rejects_late_publications() {
        let inbox = inbox();
        let activity = inbox
            .write(Origin::Operations, Persistence::PendingOperation, None)
            .unwrap();
        inbox.close();
        assert!(inbox.current().is_empty());
        activity.finish(State::Complete);
        let updates = inbox.0.latest.lock().unwrap().updates.take();
        assert_eq!(updates.last().unwrap().state, State::Cancelled);
        assert!(inbox
            .write(Origin::Operations, Persistence::PendingOperation, None)
            .is_none());
    }

    #[test]
    fn active_and_recent_storage_are_bounded() {
        let inbox = inbox();
        let active = (0..ACTIVE_LIMIT)
            .map(|_| inbox.lease(Origin::Operations, None).unwrap())
            .collect::<Vec<_>>();
        assert!(inbox.lease(Origin::Operations, None).is_none());
        assert_eq!(inbox.current().len(), ACTIVE_LIMIT);
        drop(active);
        let mut recent = inbox.0.latest.lock().unwrap();
        assert_eq!(recent.active.len(), 0);
        assert!(recent.omitted > 0);
        assert!(recent.updates.take().len() <= UPDATE_LIMIT);
    }

    #[test]
    fn scopes_allow_account_only_and_distinguish_roots() {
        let account = ActivityInbox::new(Scope {
            account: AccountId("account-test".into()),
            root: None,
        });
        let rooted = inbox();
        assert!(account.scope().root.is_none());
        assert_ne!(account.scope().root, rooted.scope().root);
        assert_ne!(account.scope().account, AccountId("other".into()));
    }

    #[test]
    fn concurrent_producers_keep_per_activity_sequence_monotonic() {
        let inbox = inbox();
        let mut workers = Vec::new();
        for _ in 0..8 {
            let inbox = inbox.clone();
            workers.push(std::thread::spawn(move || {
                for _ in 0..40 {
                    let activity = inbox.lease(Origin::Operations, None).unwrap();
                    activity.finish(State::Complete);
                }
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(inbox.current().is_empty());
        let updates = inbox.recent();
        let mut sequences = std::collections::BTreeMap::new();
        for update in updates {
            if let Some(previous) = sequences.get(&update.id) {
                assert!(update.sequence > *previous);
            }
            sequences.insert(update.id, update.sequence);
        }
    }

    #[test]
    fn lookup_outcomes_are_consolidated_without_per_query_activities() {
        let inbox = inbox();
        for outcome in [
            LookupOutcome::Found,
            LookupOutcome::NotFound,
            LookupOutcome::Rejected,
            LookupOutcome::Unavailable,
        ] {
            inbox.record_lookup(outcome);
        }
        assert!(inbox.current().is_empty());
        let summary = inbox.lookup_summary();
        assert_eq!(summary.total, 4);
        assert_eq!(summary.found, 1);
        assert_eq!(summary.not_found, 1);
        assert_eq!(summary.rejected, 1);
        assert_eq!(summary.unavailable, 1);
    }

    #[test]
    fn sqlite_error_codes_preserve_busy_locked_and_extended_classification() {
        let busy_code = rusqlite::ffi::SQLITE_BUSY | (1 << 8);
        let locked_code = rusqlite::ffi::SQLITE_LOCKED | (2 << 8);
        let busy = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(busy_code), None);
        let locked = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(locked_code), None);
        assert_eq!(
            SqliteFailure::classify(&busy),
            Some(SqliteFailure::Busy(busy_code))
        );
        assert_eq!(
            SqliteFailure::classify(&locked),
            Some(SqliteFailure::Locked(locked_code))
        );

        let summary_inbox = inbox();
        summary_inbox.record_lookup_failure(SqliteFailure::Busy(busy_code));
        summary_inbox.record_lookup_failure(SqliteFailure::Locked(locked_code));
        let summary = summary_inbox.lookup_summary();
        assert_eq!(summary.total, 2);
        assert_eq!(summary.sqlite_busy, 1);
        assert_eq!(summary.sqlite_locked, 1);
        assert_eq!(summary.sqlite_other, 0);

        let slow_inbox = inbox();
        let started = Instant::now() - SLOW_LOOKUP_THRESHOLD - Duration::from_millis(1);
        let lookup = slow_inbox
            .begin_lookup_at(Origin::Detectors, started, None)
            .unwrap();
        slow_inbox.promote_slow_lookups();
        lookup.finish(
            LookupOutcome::SqliteFailure,
            Some(SqliteFailure::Busy(busy_code)),
        );
        assert!(slow_inbox.recent().iter().any(|activity| {
            activity.kind == Kind::Lookup
                && activity.state == State::Unavailable
                && activity.sqlite_failure == Some(SqliteFailure::Busy(busy_code))
        }));
    }

    #[tokio::test]
    async fn lookup_summary_notifies_without_per_query_activity_records() {
        let inbox = inbox();
        let changed = inbox.changed();
        inbox.record_lookup(LookupOutcome::NotFound);
        tokio::time::timeout(Duration::from_millis(50), changed)
            .await
            .unwrap();
        assert!(inbox.recent().is_empty());
        assert_eq!(inbox.lookup_summary().not_found, 1);
    }

    #[test]
    fn references_are_scoped_and_distinguish_identity_parent_and_correlation() {
        use crate::activity::{ActivityModule, ActivityReference, CorrelationReference};

        let inbox = inbox();
        let parent = ActivityReference {
            module: ActivityModule::Detectors,
            producer: 10,
            session: 4,
            account: inbox.scope().account.clone(),
            root: inbox.scope().root.clone(),
            id: ActivityId(1),
        };
        let related = ActivityReference {
            module: ActivityModule::Operations,
            producer: 20,
            session: 7,
            account: inbox.scope().account.clone(),
            root: inbox.scope().root.clone(),
            id: ActivityId(1),
        };
        assert_ne!(parent, related);

        let context = ActivityContext {
            parent: Some(parent.clone()),
            correlation: Some(CorrelationReference(related.clone())),
        };
        let context = std::thread::spawn(move || context).join().unwrap();
        let activity = inbox.enumerate(Origin::Detectors, Some(&context)).unwrap();
        let current = inbox.current().pop().unwrap();
        assert_eq!(current.identity.module, ActivityModule::Inventory);
        assert_ne!(current.identity, parent);
        assert_eq!(current.parent, Some(parent.clone()));
        assert_eq!(current.correlation, Some(CorrelationReference(related)));
        activity.finish(State::Complete);

        let incompatible = ActivityContext {
            parent: Some(ActivityReference {
                account: AccountId("another-account".into()),
                ..parent
            }),
            correlation: None,
        };
        let activity = inbox
            .enumerate(Origin::Detectors, Some(&incompatible))
            .unwrap();
        assert_eq!(inbox.current().last().unwrap().parent, None);
        activity.finish(State::Complete);
    }

    #[test]
    fn short_lookup_completes_without_promoting_an_activity() {
        let inbox = inbox();
        let lookup = inbox.begin_lookup(Origin::Detectors).unwrap();
        inbox.promote_slow_lookups();
        assert!(inbox.current().is_empty());
        lookup.finish(LookupOutcome::Found, None);
        assert!(inbox.current().is_empty());
        assert!(!inbox
            .recent()
            .iter()
            .any(|activity| activity.kind == Kind::Lookup));
        assert_eq!(inbox.lookup_summary().found, 1);
    }

    #[test]
    fn slow_lookup_is_promoted_while_running_then_removed_on_completion() {
        let inbox = inbox();
        let started = Instant::now() - SLOW_LOOKUP_THRESHOLD - Duration::from_millis(1);
        let lookup = inbox
            .begin_lookup_at(Origin::Operations, started, None)
            .unwrap();
        inbox.promote_slow_lookups();
        let active = inbox.current();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].kind, Kind::Lookup);
        assert_eq!(active[0].state, State::Running);
        assert_eq!(active[0].origin, Origin::Operations);
        assert_eq!(active[0].started, started);

        lookup.finish(LookupOutcome::Unavailable, None);
        assert!(inbox.current().is_empty());
        assert!(inbox.recent().iter().any(|activity| {
            activity.kind == Kind::Lookup && activity.state == State::Unavailable
        }));
        assert_eq!(inbox.lookup_summary().unavailable, 1);
    }

    #[test]
    fn completion_racing_promotion_cannot_leave_a_stale_activity() {
        let inbox = inbox();
        let started = Instant::now() - SLOW_LOOKUP_THRESHOLD - Duration::from_millis(1);
        let lookup = inbox
            .begin_lookup_at(Origin::Detectors, started, None)
            .unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(3));
        let promote_inbox = inbox.clone();
        let promote_barrier = barrier.clone();
        let promoter = std::thread::spawn(move || {
            promote_barrier.wait();
            promote_inbox.promote_slow_lookups();
        });
        let finish_barrier = barrier.clone();
        let finisher = std::thread::spawn(move || {
            finish_barrier.wait();
            lookup.finish(LookupOutcome::Found, None);
        });
        barrier.wait();
        promoter.join().unwrap();
        finisher.join().unwrap();
        assert!(inbox.current().is_empty());
        let lookup_updates = inbox
            .recent()
            .into_iter()
            .filter(|activity| activity.kind == Kind::Lookup)
            .collect::<Vec<_>>();
        assert!(
            lookup_updates.is_empty() || lookup_updates.last().unwrap().state == State::Complete
        );
        assert_eq!(inbox.lookup_summary().found, 1);
    }

    #[test]
    fn tracking_capacity_and_inbox_closure_bound_slow_lookup_state() {
        let inbox = inbox();
        let started = Instant::now() - SLOW_LOOKUP_THRESHOLD - Duration::from_millis(1);
        let lookups = (0..LOOKUP_LIMIT)
            .map(|_| {
                inbox
                    .begin_lookup_at(Origin::Detectors, started, None)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert!(inbox
            .begin_lookup_at(Origin::Operations, started, None)
            .is_none());
        inbox.promote_slow_lookups();
        let promoted = inbox.current();
        assert_eq!(promoted.len(), ACTIVE_LIMIT);
        inbox.close();
        assert!(inbox.current().is_empty());
        inbox.promote_slow_lookups();
        for lookup in lookups {
            lookup.finish(LookupOutcome::NotFound, None);
        }
        assert!(inbox.current().is_empty());
        let updates = inbox.recent();
        for activity in promoted {
            assert!(updates
                .iter()
                .any(|update| { update.id == activity.id && update.state == State::Cancelled }));
        }
    }

    #[test]
    fn repeated_short_lookup_cost_with_and_without_activity_reporting() {
        use crate::inventory::{
            models::{
                InventoryLookup, InventoryLookupStatus, InventoryScopeQuery, InventoryWrite,
                PersistedEffect, WriteStatus,
            },
            Inventory, InventoryConfig,
        };
        use crate::models::{DateTime, Evidence, FileIdentity, ItemId, RemoteId};

        const ITERATIONS: u32 = 10_000;
        const ENUMERATION_ROWS: u32 = 64;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "drivesync-inventory-observability-cost-{}-{}",
            std::process::id(),
            nonce
        ));
        let account = AccountId("inventory-cost-account".into());
        let config = || InventoryConfig {
            directory: directory.clone(),
            account_id: account.clone(),
        };
        let plain = Inventory::open(config()).unwrap();
        let inbox = ActivityInbox::new(Scope {
            account: account.clone(),
            root: Some(SyncRootId("inventory-cost-root".into())),
        });
        let observed =
            Inventory::open_observed(config(), inbox.clone(), Origin::Detectors).unwrap();
        for index in 0..ENUMERATION_ROWS {
            let item = format!("item-{index:03}");
            assert_eq!(
                plain
                    .write(InventoryWrite {
                        operation_id: crate::models::Id(format!("seed-{item}")),
                        item_id: ItemId(item.clone()),
                        identity: FileIdentity {
                            account_id: account.clone(),
                            sync_root_id: SyncRootId("inventory-cost-root".into()),
                            item_id: Some(ItemId(item)),
                            remote_id: Some(RemoteId(format!("remote-{index:03}"))),
                            local_identity: Evidence::NotCollected,
                        },
                        expected_revision: Some(0),
                        effect: PersistedEffect::ItemRegistered { local_path: None },
                        recorded_at: DateTime { unix_millis: 1 },
                    })
                    .status,
                WriteStatus::Written
            );
        }
        let request = || InventoryLookup {
            account_id: account.clone(),
            sync_root_id: SyncRootId("inventory-cost-root".into()),
            item_id: None,
            remote_id: Some(RemoteId("missing-record".into())),
            local_identity: Evidence::NotCollected,
            local_path: None,
        };
        let found_request = || InventoryLookup {
            account_id: account.clone(),
            sync_root_id: SyncRootId("inventory-cost-root".into()),
            item_id: Some(ItemId("item-000".into())),
            remote_id: None,
            local_identity: Evidence::NotCollected,
            local_path: None,
        };
        for _ in 0..1_000 {
            assert_eq!(
                plain.lookup(request()).status,
                InventoryLookupStatus::NotFound
            );
            assert_eq!(
                observed.lookup(request()).status,
                InventoryLookupStatus::NotFound
            );
        }
        let measure_lookups = |inventory: &Inventory, consume_snapshots: bool| {
            let started = Instant::now();
            for index in 0..ITERATIONS {
                let input = if index % 2 == 0 {
                    found_request()
                } else {
                    request()
                };
                std::hint::black_box(inventory.lookup(input).status);
                if consume_snapshots && index % 100 == 99 {
                    std::hint::black_box(inbox.current());
                    std::hint::black_box(inbox.recent());
                    std::hint::black_box(inbox.lookup_summary());
                }
            }
            started.elapsed().as_nanos() / u128::from(ITERATIONS)
        };
        let measure_enumerations = |inventory: &Inventory| {
            let query = InventoryScopeQuery {
                account_id: account.clone(),
                sync_root_id: SyncRootId("inventory-cost-root".into()),
            };
            let started = Instant::now();
            for _ in 0..100 {
                std::hint::black_box(inventory.enumerate(query.clone()).unwrap());
            }
            started.elapsed().as_nanos() / 100
        };
        let measure_concurrent_readers_and_writer =
            |inventory: &Inventory, mode: &str, round: u32| {
                let started = Instant::now();
                std::thread::scope(|scope| {
                    for _ in 0..4 {
                        let account = account.clone();
                        scope.spawn(move || {
                            for _ in 0..500 {
                                std::hint::black_box(inventory.lookup(InventoryLookup {
                                    account_id: account.clone(),
                                    sync_root_id: SyncRootId("inventory-cost-root".into()),
                                    item_id: Some(ItemId("item-000".into())),
                                    remote_id: None,
                                    local_identity: Evidence::NotCollected,
                                    local_path: None,
                                }));
                            }
                        });
                    }
                    let account = account.clone();
                    let mode = mode.to_owned();
                    scope.spawn(move || {
                        for index in 0..32 {
                            let item = format!("concurrent-{mode}-{round}-{index}");
                            assert_eq!(
                                inventory
                                    .write(InventoryWrite {
                                        operation_id: crate::models::Id(format!("write-{item}")),
                                        item_id: ItemId(item.clone()),
                                        identity: FileIdentity {
                                            account_id: account.clone(),
                                            sync_root_id: SyncRootId("inventory-cost-root".into()),
                                            item_id: Some(ItemId(item)),
                                            remote_id: None,
                                            local_identity: Evidence::NotCollected,
                                        },
                                        expected_revision: Some(0),
                                        effect: PersistedEffect::ItemRegistered {
                                            local_path: None
                                        },
                                        recorded_at: DateTime { unix_millis: 2 },
                                    })
                                    .status,
                                WriteStatus::Written
                            );
                        }
                    });
                });
                started.elapsed().as_nanos()
            };
        let (mut plain_samples, mut observed_samples, mut consumer_samples, mut paired_deltas) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for round in 0..7 {
            if round % 2 == 0 {
                let plain_sample = measure_lookups(&plain, false);
                let observed_sample = measure_lookups(&observed, false);
                let consumer_sample = measure_lookups(&observed, true);
                plain_samples.push(plain_sample);
                observed_samples.push(observed_sample);
                consumer_samples.push(consumer_sample);
                paired_deltas.push(observed_sample as i128 - plain_sample as i128);
            } else {
                let consumer_sample = measure_lookups(&observed, true);
                let observed_sample = measure_lookups(&observed, false);
                let plain_sample = measure_lookups(&plain, false);
                observed_samples.push(observed_sample);
                plain_samples.push(plain_sample);
                consumer_samples.push(consumer_sample);
                paired_deltas.push(observed_sample as i128 - plain_sample as i128);
            }
        }
        plain_samples.sort_unstable();
        observed_samples.sort_unstable();
        consumer_samples.sort_unstable();
        paired_deltas.sort_unstable();
        let plain_median = plain_samples[plain_samples.len() / 2];
        let observed_median = observed_samples[observed_samples.len() / 2];
        let consumer_median = consumer_samples[consumer_samples.len() / 2];
        let paired_delta_median = paired_deltas[paired_deltas.len() / 2];
        let (mut plain_enumeration_samples, mut observed_enumeration_samples) =
            (Vec::new(), Vec::new());
        for round in 0..7 {
            if round % 2 == 0 {
                plain_enumeration_samples.push(measure_enumerations(&plain));
                observed_enumeration_samples.push(measure_enumerations(&observed));
            } else {
                observed_enumeration_samples.push(measure_enumerations(&observed));
                plain_enumeration_samples.push(measure_enumerations(&plain));
            }
        }
        plain_enumeration_samples.sort_unstable();
        observed_enumeration_samples.sort_unstable();
        let plain_enumeration_ns = plain_enumeration_samples[3];
        let observed_enumeration_ns = observed_enumeration_samples[3];
        let (mut plain_concurrent_samples, mut observed_concurrent_samples) =
            (Vec::new(), Vec::new());
        for round in 0..7 {
            if round % 2 == 0 {
                plain_concurrent_samples.push(measure_concurrent_readers_and_writer(
                    &plain, "plain", round,
                ));
                observed_concurrent_samples.push(measure_concurrent_readers_and_writer(
                    &observed, "observed", round,
                ));
            } else {
                observed_concurrent_samples.push(measure_concurrent_readers_and_writer(
                    &observed, "observed", round,
                ));
                plain_concurrent_samples.push(measure_concurrent_readers_and_writer(
                    &plain, "plain", round,
                ));
            }
        }
        plain_concurrent_samples.sort_unstable();
        observed_concurrent_samples.sort_unstable();
        eprintln!(
            "inventory-observability-cost rounds=7 lookups_per_round={ITERATIONS} results=found,not_found plain_median_ns_per_lookup={plain_median} plain_range_ns_per_lookup={}..{} plain_p95_ns_per_lookup={} produced_median_ns_per_lookup={observed_median} produced_range_ns_per_lookup={}..{} produced_p95_ns_per_lookup={} produced_and_snapshots_median_ns_per_lookup={consumer_median} consumer_range_ns_per_lookup={}..{} consumer_p95_ns_per_lookup={} paired_median_delta_ns_per_lookup={paired_delta_median} paired_delta_range_ns_per_lookup={}..{} enumeration_rows={ENUMERATION_ROWS} plain_median_ns_per_enumeration={plain_enumeration_ns} plain_enumeration_range_ns={}..{} produced_median_ns_per_enumeration={observed_enumeration_ns} produced_enumeration_range_ns={}..{} concurrent_workload=4_readers_500_found_each_plus_32_writes plain_median_total_ns={} plain_range_total_ns={}..{} observed_median_total_ns={} observed_range_total_ns={}..{}",
            plain_samples[0], plain_samples[6], plain_samples[6],
            observed_samples[0], observed_samples[6], observed_samples[6],
            consumer_samples[0], consumer_samples[6], consumer_samples[6],
            paired_deltas[0], paired_deltas[6],
            plain_enumeration_samples[0], plain_enumeration_samples[6],
            observed_enumeration_samples[0], observed_enumeration_samples[6],
            plain_concurrent_samples[3], plain_concurrent_samples[0],
            plain_concurrent_samples[6], observed_concurrent_samples[3],
            observed_concurrent_samples[0], observed_concurrent_samples[6],
        );
        assert_eq!(
            plain.lookup(request()).status,
            observed.lookup(request()).status
        );
        drop((plain, observed, inbox));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
