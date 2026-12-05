//! Account-scoped coordination of pure analysis, ordered execution, and status publication.
mod analyzer;
mod audit;
pub(crate) mod consolidation;
mod initial_sync;
pub(crate) mod observations;
use consolidation::{Consolidator, Coordinator, OperationCounts, Phase, Plan, Snapshots};

mod models;
mod operations;
pub(crate) use operations::{
    activity as operation_activity, models::OperationResultStatus as DispatchStatus,
};
pub(crate) mod pending;
mod refresh;
pub(crate) use crate::detectors::activity::Source;
use crate::{
    accounts::Accounts,
    activity::{ActivityContext, CorrelationReference, Scope},
    detectors::{activity::ActivityInbox, File, ObservationCoverage},
    inventory::{
        models::WriteStatus, ActivityInbox as InventoryInbox, ActivityOrigin, Inventory,
        InventoryConfig,
    },
    models::{DateTime, Evidence, Id},
    providers::google::GoogleDriveClient,
    synchronization::*,
};
use analyzer::{
    activity::{ActivityInbox as AnalyzerInbox, Snapshot as AnalyzerSnapshot},
    DecisionStatus, ExecutionStatus,
};
pub(crate) use models::OrchestratorConfig;
use models::ProcessingOutcome;
use operations::{
    models::{
        ExecuteOperationRequest, OperationAction, OperationResultStatus, OperatorConfig,
        OperatorErrorKind,
    },
    ActivityInbox as OperationsInbox, ActivityScope as OperationsScope, Operator, OperatorFactory,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, watch, RwLock};
const QUEUE_CAPACITY: usize = 32;

pub(crate) struct ActivityChannels {
    pub(crate) detectors: ActivityInbox,
    pub(crate) inventory: InventoryInbox,
}

/// Producer handle to a bounded per-account File queue. It exposes no Analyzer or Operator.
pub(crate) struct OrchestratorHandle {
    on_demand: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) admission: Arc<tokio::sync::Mutex<()>>,
    config: OrchestratorConfig,
    files: mpsc::Sender<Command>,
    stop: watch::Sender<bool>,
    finished: watch::Receiver<bool>,
    status: watch::Receiver<SynchronizationStatus>,
    snapshots: Snapshots,
    pub(crate) coordinator: Arc<Coordinator>,
    pub(crate) observations: Arc<observations::Observations>,
    #[cfg(test)]
    analyzer_activities: AnalyzerInbox,
    detector_activities: ActivityInbox,
    #[cfg(test)]
    operation_activities: OperationsInbox,
    inventory_activities: InventoryInbox,
    capture_epoch: Arc<std::sync::atomic::AtomicU64>,
    local_refresh: Arc<tokio::sync::Notify>,
    remote_refresh: Arc<tokio::sync::Notify>,
}
impl Drop for OrchestratorHandle {
    fn drop(&mut self) {
        self.detector_activities.close();
        self.inventory_activities.close();
        self.stop.send_replace(true);
    }
}
impl OrchestratorHandle {
    pub(crate) fn set_on_demand(&self, enabled: bool) {
        self.on_demand
            .store(enabled, std::sync::atomic::Ordering::Release);
        self.request_refresh();
    }

    pub(crate) async fn attach_auditor(&self, detectors: Arc<crate::detectors::Detectors>) {
        let _ = self.files.send(Command::AttachAuditor(detectors)).await;
    }

    pub(crate) async fn audit(
        &self,
        requested: std::time::Instant,
    ) -> crate::EngineResult<SynchronizationAudit> {
        let (reply, receive) = tokio::sync::oneshot::channel();
        self.files
            .send(Command::Audit(requested, reply))
            .await
            .map_err(|_| audit::stopped())?;
        receive.await.map_err(|_| audit::stopped())?
    }

    pub(crate) fn stopping(&self) -> bool {
        *self.stop.borrow() || self.is_finished()
    }

    /// A reviewed choice invalidates older rounds and wakes both evidence producers.
    pub(crate) fn request_refresh(&self) {
        self.capture_epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.local_refresh.notify_one();
        self.remote_refresh.notify_one();
    }
    /// Sample before source I/O; effects invalidate captures that started in an older epoch.
    pub(crate) fn collection_epoch(&self) -> u64 {
        self.capture_epoch.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// Await a coalesced request to collect current local evidence.
    pub(crate) async fn local_refresh(&self) {
        self.local_refresh.notified().await;
    }
    /// Await a coalesced request to collect current remote evidence.
    pub(crate) async fn remote_refresh(&self) {
        self.remote_refresh.notified().await;
    }
    pub(crate) async fn complete_round(
        &self,
        round: pending::CompletedRound,
    ) -> Result<(), SynchronizationErrorKind> {
        self.files
            .send(Command::RoundCompleted(round))
            .await
            .map_err(|_| SynchronizationErrorKind::Stopped)
    }
    pub(crate) fn config(&self) -> &OrchestratorConfig {
        &self.config
    }
    pub(crate) fn is_finished(&self) -> bool {
        *self.finished.borrow()
    }
    pub(crate) fn status(&self) -> SynchronizationStatus {
        self.status.borrow().clone()
    }
    #[cfg(test)]
    pub(crate) fn subscribe_snapshots(&self) -> Snapshots {
        self.snapshots.clone()
    }

    pub(crate) fn snapshot(&self) -> Arc<consolidation::RootSnapshot> {
        self.snapshots.latest()
    }

    #[cfg(test)]
    fn operation_activity(&self) -> Vec<operations::Activity> {
        self.operation_activities.current()
    }

    #[cfg(test)]
    fn analyzer_activity(&self) -> AnalyzerSnapshot {
        self.analyzer_activities.snapshot()
    }

    pub(crate) fn subscribe(&self) -> SynchronizationSubscription {
        SynchronizationSubscription {
            receiver: self.status.clone(),
        }
    }
    /// Backpressure keeps observations bounded; a stopped worker rejects new work.
    pub(crate) async fn submit(&self, file: File) -> Result<(), SynchronizationErrorKind> {
        self.submit_correlated(file, None).await
    }

    pub(crate) async fn submit_correlated(
        &self,
        file: File,
        correlation: Option<CorrelationReference>,
    ) -> Result<(), SynchronizationErrorKind> {
        if *self.stop.borrow() || self.is_finished() {
            return Err(SynchronizationErrorKind::Stopped);
        }
        self.files
            .send(Command::File(Box::new(file), correlation))
            .await
            .map_err(|_| SynchronizationErrorKind::Stopped)
    }
    pub(crate) async fn source_status(
        &self,
        source: Source,
        scanning: bool,
        issue: Option<SynchronizationIssue>,
    ) -> Result<(), SynchronizationErrorKind> {
        self.files
            .send(Command::Source(source, scanning, issue))
            .await
            .map_err(|_| SynchronizationErrorKind::Stopped)
    }
    pub(crate) async fn source_capture(
        &self,
        source: Source,
        complete_epoch: Option<u64>,
    ) -> Result<(), SynchronizationErrorKind> {
        self.files
            .send(Command::Capture(source, complete_epoch))
            .await
            .map_err(|_| SynchronizationErrorKind::Stopped)
    }
    /// Stops accepting work, drains only the currently executing step, and waits for termination.
    pub(crate) async fn stop(&self) -> SynchronizationStatus {
        self.detector_activities.close();
        self.stop.send_replace(true);
        let mut finished = self.finished.clone();
        while !*finished.borrow_and_update() {
            if finished.changed().await.is_err() {
                break;
            }
        }
        self.status()
    }
}
/// Opens the existing Inventory and operator services without collecting or interpreting evidence.
pub(crate) fn open(
    config: OrchestratorConfig,
    directory: PathBuf,
    accounts: Accounts,
    client: GoogleDriveClient,
    ownership: Arc<RwLock<()>>,
    writer: Arc<dyn Send + Sync>,
    activity_channels: ActivityChannels,
) -> Result<OrchestratorHandle, SynchronizationErrorKind> {
    let ActivityChannels {
        detectors: detector_activities,
        inventory: inventory_activities,
    } = activity_channels;
    let scope = detector_activities.scope();
    if scope.account != config.roots.account_id || scope.root != config.sync_root_id {
        return Err(SynchronizationErrorKind::InvalidConfiguration);
    }
    if inventory_activities.scope().account != config.roots.account_id
        || inventory_activities.scope().root.as_ref() != Some(&config.sync_root_id)
    {
        return Err(SynchronizationErrorKind::InvalidConfiguration);
    }
    let inventory = Arc::new(
        Inventory::open_observed(
            InventoryConfig {
                directory,
                account_id: config.roots.account_id.clone(),
            },
            inventory_activities.clone(),
            ActivityOrigin::Operations,
        )
        .map_err(|_| SynchronizationErrorKind::InventoryUnavailable)?,
    );
    let initial_sync = initial_sync::InitialSync::open(inventory.clone(), &config)?;
    let operator = operations::DefaultOperatorFactory::new(accounts, inventory, client)
        .create(OperatorConfig {
            expected_root_identity: config.expected_root_identity.clone(),
            trash_propagation_authorized: config.trash_propagation_authorized,
            initial_association_authorized: config.initial_association_authorized,
            account_id: config.roots.account_id.clone(),
            sync_root_id: config.sync_root_id.clone(),
            provider_id: config.provider_id.clone(),
            local_root: config.roots.local_root.clone(),
            remote_root_id: config.roots.remote_root_id.clone(),
        })
        .map_err(|error| match error.code {
            OperatorErrorKind::UnsupportedProvider => SynchronizationErrorKind::UnsupportedProvider,
            OperatorErrorKind::PermissionDenied => SynchronizationErrorKind::AccountUnavailable,
            _ => SynchronizationErrorKind::LocalRootUnavailable,
        })?;
    Ok(start_guarded(
        config,
        operator,
        ownership,
        QUEUE_CAPACITY,
        Some(writer),
        initial_sync,
        ActivityChannels {
            detectors: detector_activities,
            inventory: inventory_activities,
        },
    ))
}
#[cfg(test)]
fn start(
    config: OrchestratorConfig,
    operator: Box<dyn Operator>,
    ownership: Arc<RwLock<()>>,
    capacity: usize,
) -> OrchestratorHandle {
    let inbox = ActivityInbox::test_scope(crate::detectors::activity::Scope {
        account: config.roots.account_id.clone(),
        root: config.sync_root_id.clone(),
    });
    let inventory = InventoryInbox::new(crate::inventory::ActivityScope {
        account: config.roots.account_id.clone(),
        root: Some(config.sync_root_id.clone()),
    });
    start_guarded(
        config,
        operator,
        ownership,
        capacity,
        None,
        initial_sync::InitialSync::default(),
        ActivityChannels {
            detectors: inbox,
            inventory,
        },
    )
}
fn start_guarded(
    config: OrchestratorConfig,
    operator: Box<dyn Operator>,
    ownership: Arc<RwLock<()>>,
    capacity: usize,
    writer: Option<Arc<dyn Send + Sync>>,
    initial_sync: initial_sync::InitialSync,
    activity_channels: ActivityChannels,
) -> OrchestratorHandle {
    let ActivityChannels {
        detectors: detector_activities,
        inventory: inventory_activities,
    } = activity_channels;
    let mut initial = SynchronizationStatus::new(
        config.roots.account_id.clone(),
        SynchronizationState::Waiting,
    );
    initial.activity = SynchronizationActivity::Observing;
    let (status, status_rx) = watch::channel(initial);
    let (stop, stop_rx) = watch::channel(false);
    let (finished, finished_rx) = watch::channel(false);
    let (files, files_rx) = mpsc::channel(capacity);
    let coordinator = Coordinator::new(&config);
    let observations = Arc::new(observations::Observations::default());
    let capture_epoch = coordinator.epoch.clone();
    let local_refresh = Arc::new(tokio::sync::Notify::new());
    let remote_refresh = Arc::new(tokio::sync::Notify::new());
    let operation_activities = OperationsInbox::new(OperationsScope {
        account: config.roots.account_id.clone(),
        root: config.sync_root_id.clone(),
    });
    let analyzer_activities = AnalyzerInbox::new(Scope {
        account: config.roots.account_id.clone(),
        root: config.sync_root_id.clone(),
    });
    let (consolidator, snapshots) = Consolidator::new(
        coordinator.clone(),
        detector_activities.clone(),
        operation_activities.clone(),
        inventory_activities.clone(),
        analyzer_activities.clone(),
    );
    let admission = Arc::new(tokio::sync::Mutex::new(()));
    let on_demand = Arc::new(std::sync::atomic::AtomicBool::new(config.roots.on_demand));
    let mut worker = Orchestrator {
        on_demand: on_demand.clone(),
        initial_sync,
        observations: observations.clone(),
        admission: admission.clone(),
        audits: Default::default(),
        coordinator: coordinator.clone(),
        operation_counts: OperationCounts::default(),
        analyzer_activities: analyzer_activities.clone(),
        operation_activities: operation_activities.clone(),
        _writer: writer,
        capture_epoch: capture_epoch.clone(),
        local_refresh: local_refresh.clone(),
        remote_refresh: remote_refresh.clone(),
        config: config.clone(),
        operator,
        status: status.clone(),
        stop: stop_rx,
        blockers: BTreeMap::new(),
        pending: BTreeMap::new(),
        sources: BTreeMap::new(),
        scanning_sources: BTreeSet::new(),
        complete_captures: BTreeMap::new(),
        recovery_failed: false,
        refresh_after: None,
        refresh_wait: None,
        affected: Default::default(),
        unchanged: BTreeMap::new(),
        reconciliation: Default::default(),
        retries: Default::default(),
    };
    let task = tokio::spawn(async move {
        worker.run(files_rx, ownership).await;
    });
    tokio::spawn(consolidator.supervise(
        task,
        files.downgrade(),
        stop.subscribe(),
        status,
        finished,
    ));
    OrchestratorHandle {
        on_demand,
        admission,
        config,
        files,
        stop,
        finished: finished_rx,
        status: status_rx,
        snapshots,
        coordinator,
        observations,
        #[cfg(test)]
        analyzer_activities,
        detector_activities,
        #[cfg(test)]
        operation_activities,
        inventory_activities,
        capture_epoch,
        local_refresh,
        remote_refresh,
    }
}
enum Command {
    AttachAuditor(Arc<crate::detectors::Detectors>),
    Audit(
        std::time::Instant,
        tokio::sync::oneshot::Sender<crate::EngineResult<SynchronizationAudit>>,
    ),
    File(Box<File>, Option<CorrelationReference>),
    Source(Source, bool, Option<SynchronizationIssue>),
    Capture(Source, Option<u64>),
    RoundCompleted(pending::CompletedRound),
}
struct Orchestrator {
    on_demand: Arc<std::sync::atomic::AtomicBool>,
    observations: Arc<observations::Observations>,
    initial_sync: initial_sync::InitialSync,
    admission: Arc<tokio::sync::Mutex<()>>,
    audits: audit::Audits,
    coordinator: Arc<Coordinator>,
    operation_counts: OperationCounts,
    analyzer_activities: AnalyzerInbox,
    operation_activities: OperationsInbox,
    _writer: Option<Arc<dyn Send + Sync>>,
    capture_epoch: Arc<std::sync::atomic::AtomicU64>,
    local_refresh: Arc<tokio::sync::Notify>,
    remote_refresh: Arc<tokio::sync::Notify>,
    config: OrchestratorConfig,
    operator: Box<dyn Operator>,
    status: watch::Sender<SynchronizationStatus>,
    stop: watch::Receiver<bool>,
    blockers: BTreeMap<SynchronizationItem, (SynchronizationItem, SynchronizationIssue)>,
    pending: BTreeMap<SynchronizationItem, SynchronizationPending>,
    sources: BTreeMap<Source, Option<SynchronizationIssue>>,
    scanning_sources: BTreeSet<Source>,
    complete_captures: BTreeMap<Source, u64>,
    recovery_failed: bool,
    refresh_after: Option<u64>,
    refresh_wait: Option<crate::performance::Sample>,
    affected: refresh::Refresh,
    unchanged: BTreeMap<crate::models::ItemId, File>,
    reconciliation: pending::Reconciliation,
    retries: pending::Retries,
}
impl Orchestrator {
    async fn run(&mut self, mut files: mpsc::Receiver<Command>, ownership: Arc<RwLock<()>>) {
        {
            let gate = self.admission.clone();
            let _admission = gate.lock().await;
            let preparation = self.coordinator.begin(Phase::Preparing, None);
            let _lease = ownership.clone().read_owned().await;
            drop(preparation);
            self.recover_pending().await;
        }
        self.coordinator.mark_ready();
        loop {
            let automatic = self.audit_eligible() || !self.audits.requests.is_empty();
            let file = tokio::select! {biased;
                _=self.stop.changed()=>break,
                file=files.recv()=>match file {Some(file)=>file,None=>break},
                _=std::future::ready(()), if automatic => {
                    // The worker owns normal execution admission. Queued work wins above;
                    // assisted choices already waiting on the gate win its FIFO admission.
                    let gate = self.admission.clone();
                    let _admission = tokio::select! {biased;
                        _=self.stop.changed()=>break,
                        guard=gate.lock()=>guard,
                    };
                    if !files.is_empty() || (!self.audit_eligible() && self.audits.requests.is_empty()) { continue; }
                    let _owner = tokio::select! {biased;
                        _=self.stop.changed()=>break,
                        guard=ownership.clone().read_owned()=>guard,
                    };
                    if !files.is_empty() { continue; }
                    let requests = std::mem::take(&mut self.audits.requests);
                    let requested = requests.iter().map(|(time, _)| *time).max()
                        .unwrap_or_else(std::time::Instant::now);
                    let result = self.run_audit(requested).await;
                    if !self.coordinator.publish_boundary().await { break; }
                    for (_, reply) in requests { let _ = reply.send(result.clone()); }
                    continue;
                },
            };
            if *self.stop.borrow() {
                break;
            }
            let gate = self.admission.clone();
            let _admission = tokio::select! {biased;
                _=self.stop.changed()=>break,
                guard=gate.lock()=>guard,
            };
            // A complete plan holds the connection owner's lease against credential removal.
            let correlation = match &file {
                Command::File(_, correlation) => correlation.clone(),
                _ => None,
            };
            let waiting = self.coordinator.begin(Phase::Ownership, correlation);
            let _lease = tokio::select! {biased;
                _=self.stop.changed()=>break,
                lease=ownership.clone().read_owned()=>lease,
            };
            drop(waiting);
            if *self.stop.borrow() {
                break;
            }
            match file {
                Command::AttachAuditor(detectors) => self.audits.detectors = Some(detectors),
                Command::Audit(requested, reply) => {
                    self.audits.requests.push((requested, reply));
                }
                Command::File(file, correlation) => {
                    let input = (*file).clone();
                    let result = self.process_correlated(*file, correlation).await;
                    self.initial_sync.assessed(
                        &input,
                        &result,
                        self.capture_epoch.load(std::sync::atomic::Ordering::SeqCst),
                        &self.blockers,
                    );
                }
                Command::Capture(source, epoch) => {
                    let _update = self.coordinator.begin(Phase::SourceUpdate, None);
                    self.record_capture(source, epoch);
                }
                Command::RoundCompleted(round) => {
                    self.initial_sync.seal(round.source, round.epoch.is_some());
                    self.reconciliation.complete(round);
                    self.reconcile_pending();
                    self.settle();
                }
                Command::Source(source, scanning, issue) => {
                    if !scanning && issue.is_some() {
                        self.record_capture(source, None);
                    }
                    if source == Source::Remote
                        && issue.is_none()
                        && (self.recovery_failed
                            || self.blockers.values().any(|(_, i)| {
                                matches!(
                                    i.kind,
                                    SynchronizationIssueKind::RecoveryRequired
                                        | SynchronizationIssueKind::TrashRecoveryRequired
                                )
                            }))
                    {
                        self.recover_pending().await;
                    }
                    let source_update = self.coordinator.begin(Phase::SourceUpdate, None);
                    self.sources.insert(source, issue);
                    if scanning {
                        self.scanning_sources.insert(source);
                    } else {
                        self.scanning_sources.remove(&source);
                    }
                    drop(source_update);
                    if self.refreshing_confirmed_update()
                        && !self.recovery_failed
                        && self.blockers.is_empty()
                        && (scanning
                            || (self.sources.len() == 2
                                && self.sources.values().all(Option::is_none)))
                    {
                        self.coordinator.update(self, None);
                        continue;
                    }
                    self.settle();
                }
            }
            self.advance_initial_sync();
            self.coordinator.update(self, None);
            if !self.coordinator.publish_boundary().await {
                break;
            }
        }
        files.close();
        self.audits.requests.clear();
        // Drain a choice already admitted before announcing worker termination.
        let gate = self.admission.clone();
        let _admission = gate.lock().await;
        self.publish(
            SynchronizationState::Stopped,
            SynchronizationActivity::None,
            None,
            None,
            None,
        );
    }
    /// Retry observation-based recovery when the remote source returns; no blind command replay.
    async fn recover_pending(&mut self) {
        let checking = |item| {
            self.publish(
                SynchronizationState::Running,
                SynchronizationActivity::Recovering,
                Some(item),
                None,
                None,
            );
        };
        let recovery = self.coordinator.begin(Phase::Recovery, None);
        let results = self
            .operation_activities
            .observe_with_context(
                ActivityContext {
                    parent: Some(recovery.identity.clone()),
                    correlation: None,
                },
                self.operator.recover_with(&checking),
            )
            .await;
        drop(recovery);
        match results {
            Ok(results) => {
                let changed = self.recovery_failed || !results.is_empty();
                self.recovery_failed = false;
                for result in results {
                    let confirmed = result.assessment.outcome
                        != operations::models::ExecutionEffect::Unknown
                        && result
                            .inventory_write
                            .as_ref()
                            .is_some_and(|r| r.status == WriteStatus::Written);
                    if confirmed {
                        self.blockers
                            .retain(|_, (item, _)| !same_item(item, &result.item));
                        self.pending
                            .retain(|_, pending| !same_item(&pending.item, &result.item));
                        let epoch = self
                            .capture_epoch
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                            + 1;
                        self.wait_for_refresh(epoch);
                        self.local_refresh.notify_one();
                        self.remote_refresh.notify_one();
                    } else {
                        self.block(
                            result.item,
                            issue(
                                match result.action {
                                    OperationAction::RemoveLocal | OperationAction::TrashRemote => {
                                        SynchronizationIssueKind::TrashRecoveryRequired
                                    }
                                    _ => SynchronizationIssueKind::RecoveryRequired,
                                },
                                false,
                            ),
                        );
                    }
                }
                if changed {
                    self.settle();
                }
            }
            Err(_) => {
                self.recovery_failed = true;
                self.settle();
            }
        }
    }
    fn advance_initial_sync(&mut self) {
        let epoch = self.capture_epoch.load(std::sync::atomic::Ordering::SeqCst);
        if !self.reconciliation.current(epoch) {
            return;
        }
        self.initial_sync.observed(epoch);
        if !self.initial_sync.ready() {
            return;
        }
        let next = epoch + 1;
        match self.initial_sync.complete(next) {
            Ok(deferred) => {
                if self.initial_sync.persistence_failed {
                    let scope = key(&SynchronizationItem {
                        item_id: None,
                        remote_id: None,
                        local_path: None,
                        display_name: None,
                    });
                    self.pending.remove(&scope);
                    self.blockers.remove(&scope);
                    self.initial_sync.persistence_failed = false;
                }
                for item in deferred {
                    if self
                        .pending
                        .get(&item)
                        .is_some_and(|p| p.issue.kind == SynchronizationIssueKind::Deferred)
                    {
                        self.pending.remove(&item);
                        self.blockers.remove(&item);
                    }
                }
                let next = self
                    .capture_epoch
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    + 1;
                self.initial_sync.phase = initial_sync::Phase::Reconcile(next);
                self.wait_for_refresh(next);
                self.local_refresh.notify_one();
                self.remote_refresh.notify_one();
                self.settle();
            }
            Err(()) => {
                self.initial_sync.persistence_failed = true;
                self.block(
                    SynchronizationItem {
                        item_id: None,
                        remote_id: None,
                        local_path: None,
                        display_name: None,
                    },
                    issue(SynchronizationIssueKind::OperationFailed, true),
                );
            }
        }
    }

    fn reconcile_pending(&mut self) {
        if self.recovery_failed
            || self.blockers.values().any(|(_, issue)| {
                matches!(
                    issue.kind,
                    SynchronizationIssueKind::RecoveryRequired
                        | SynchronizationIssueKind::TrashRecoveryRequired
                )
            })
        {
            return;
        }
        let epoch = self
            .capture_epoch
            .load(std::sync::atomic::Ordering::SeqCst)
            .max(self.refresh_after.unwrap_or(0))
            .max(self.affected.latest_epoch());
        if !self.reconciliation.current(epoch) {
            return;
        }
        // Empty scopes may have no File left to discharge the post-operation observation gate.
        self.affected.advance(epoch);
        self.refresh_after = None;
        self.refresh_wait = None;
        let obsolete = self
            .pending
            .iter()
            .filter(|(_, wait)| self.reconciliation.obsolete(wait, epoch))
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in obsolete {
            self.pending.remove(&key);
            self.blockers.remove(&key);
            self.retries.resolved(&key);
        }
    }
    fn record_capture(&mut self, source: Source, epoch: Option<u64>) {
        self.reconciliation.invalidate(source);
        match epoch {
            Some(epoch) => {
                self.complete_captures.insert(source, epoch);
            }
            None => {
                self.audits.last = None;
                self.complete_captures.remove(&source);
            }
        }
        self.status.send_if_modified(|status| {
            if status.verification.is_none() {
                return false;
            }
            let verification = self.verification();
            if status.verification == Some(verification) {
                return false;
            }
            status.verification = Some(verification);
            status.updated_at = timestamp();
            true
        });
    }

    fn verification(&self) -> SynchronizationVerification {
        let required = self
            .affected
            .latest_epoch()
            .max(self.refresh_after.unwrap_or(0));
        let read = |source| {
            self.complete_captures
                .get(&source)
                .is_some_and(|epoch| *epoch >= required)
        };
        SynchronizationVerification {
            local_read: read(Source::Local),
            remote_read: read(Source::Remote),
        }
    }

    fn publish(
        &self,
        state: SynchronizationState,
        activity: SynchronizationActivity,
        item: Option<SynchronizationItem>,
        progress: Option<SynchronizationProgress>,
        issue: Option<SynchronizationIssue>,
    ) {
        self.status.send_modify(|previous| {
            let mut next = SynchronizationStatus {
                work: Default::default(),
                pending: None,
                account_id: self.config.roots.account_id.clone(),
                state,
                activity,
                current_item: item,
                current_operation: None,
                progress,
                verification: issue
                    .as_ref()
                    .is_some_and(|issue| {
                        issue.kind
                            == SynchronizationIssueKind::DeferredFor(
                                SynchronizationWait::FreshObservations,
                            )
                    })
                    .then(|| self.verification()),
                issue,
                updated_at: timestamp(),
            };
            next.work = previous.work.clone();
            next.pending = self
                .blockers
                .keys()
                .filter_map(|key| self.pending.get(key))
                .find(|pending| {
                    matches!(
                        pending.issue.kind,
                        SynchronizationIssueKind::Deferred
                            | SynchronizationIssueKind::DeferredFor(_)
                            | SynchronizationIssueKind::PreconditionFailed
                    )
                })
                .cloned();
            if next.state == SynchronizationState::Stopped {
                next.work = SynchronizationWork::default();
                next.pending = None;
            }
            *previous = next;
        });
    }
    fn publish_execution(
        &self,
        activity: SynchronizationActivity,
        item: &SynchronizationItem,
        operation: &SynchronizationOperation,
        completed: u64,
        total: u64,
    ) {
        self.status.send_modify(|previous| {
            let mut next = SynchronizationStatus {
                work: Default::default(),
                pending: None,
                account_id: self.config.roots.account_id.clone(),
                state: SynchronizationState::Running,
                activity,
                current_item: Some(item.clone()),
                current_operation: Some(operation.clone()),
                progress: Some(SynchronizationProgress { completed, total }),
                verification: (activity == SynchronizationActivity::Applying
                    && (self.refresh_after.is_some() || self.affected.pending()))
                .then(|| self.verification()),
                issue: None,
                updated_at: timestamp(),
            };
            next.work = previous.work.clone();
            next.pending = self
                .blockers
                .keys()
                .filter_map(|key| self.pending.get(key))
                .find(|pending| {
                    matches!(
                        pending.issue.kind,
                        SynchronizationIssueKind::Deferred
                            | SynchronizationIssueKind::DeferredFor(_)
                            | SynchronizationIssueKind::PreconditionFailed
                    )
                })
                .cloned();
            if activity == SynchronizationActivity::Applying && next.verification.is_some() {
                let issue = issue(
                    SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
                    true,
                );
                let since = previous
                    .pending
                    .as_ref()
                    .filter(|pending| {
                        same_item(&pending.item, item) && pending.issue.kind == issue.kind
                    })
                    .map_or_else(timestamp, |pending| pending.since);
                next.pending = Some(SynchronizationPending {
                    item: item.clone(),
                    issue,
                    since,
                    missing: Vec::new(),
                });
            }

            if next.state == SynchronizationState::Stopped {
                next.work = SynchronizationWork::default();
                next.pending = None;
            }
            *previous = next;
        });
    }
    fn block(&mut self, item: SynchronizationItem, issue: SynchronizationIssue) {
        let previous = self
            .pending
            .values()
            .find(|pending| same_item(&pending.item, &item) && pending.issue.kind == issue.kind)
            .cloned();
        self.pending
            .retain(|_, pending| !same_item(&pending.item, &item));
        self.pending.insert(
            key(&item),
            SynchronizationPending {
                item: item.clone(),
                issue: issue.clone(),
                since: previous
                    .as_ref()
                    .map_or_else(timestamp, |pending| pending.since),
                missing: previous.map_or_else(Vec::new, |pending| pending.missing),
            },
        );
        self.blockers
            .retain(|_, (blocked, _)| !same_item(blocked, &item));
        self.blockers.insert(key(&item), (item, issue));
    }
    fn wait_for_refresh(&mut self, epoch: u64) {
        self.refresh_after = Some(epoch);
        self.refresh_wait
            .get_or_insert_with(|| crate::performance::Sample::begin("post_operation_wait"));
    }
    fn refreshing_confirmed_update(&self) -> bool {
        let status = self.status.borrow();
        (self.refresh_after.is_some() || self.affected.pending())
            && status.activity == SynchronizationActivity::Applying
            && status.current_operation.as_ref().is_some_and(|operation| {
                operation.updates_local_content
                    || operation.updates_remote_content
                    || operation.newly_observed_remote
                    || operation.newly_observed_local
                    || operation.rename.is_some()
                    || operation.movement.is_some()
                    || operation.directory_creation.is_some()
                    || operation.workspace_shortcut.is_some()
                    || operation.trash.is_some()
            })
    }
    fn settle(&self) {
        let _evaluation = self.coordinator.begin(Phase::Evaluation, None);
        self.coordinator.update(self, None);
        if self.recovery_failed {
            self.publish(
                SynchronizationState::Waiting,
                SynchronizationActivity::None,
                None,
                None,
                Some(issue(SynchronizationIssueKind::RecoveryRequired, false)),
            );
            return;
        }
        if let Some(issue) = self
            .sources
            .values()
            .flatten()
            .find(|issue| is_failure(issue.kind))
        {
            self.publish(
                SynchronizationState::Failed,
                SynchronizationActivity::Observing,
                None,
                None,
                Some(issue.clone()),
            );
            return;
        }

        if let Some((_, (item, issue))) = self
            .blockers
            .iter()
            .find(|(_, (_, issue))| is_failure(issue.kind))
            .or_else(|| {
                self.blockers.iter().find(|(_, (_, issue))| {
                    matches!(
                        issue.kind,
                        SynchronizationIssueKind::TrashRefused
                            | SynchronizationIssueKind::TrashRecoveryRequired
                            | SynchronizationIssueKind::RecoveryRequired
                    )
                })
            })
            .or_else(|| self.blockers.first_key_value())
        {
            self.publish(
                if is_failure(issue.kind) {
                    SynchronizationState::Failed
                } else {
                    SynchronizationState::Waiting
                },
                SynchronizationActivity::None,
                Some(item.clone()),
                None,
                Some(issue.clone()),
            );
        } else if let Some(source) = self.scanning_sources.iter().next() {
            self.publish(
                SynchronizationState::Running,
                match source {
                    Source::Local => SynchronizationActivity::Scanning,
                    Source::Remote => SynchronizationActivity::ScanningRemote,
                },
                None,
                None,
                None,
            );
        } else if let Some(issue) = self.sources.values().flatten().next() {
            self.publish(
                if is_failure(issue.kind) {
                    SynchronizationState::Failed
                } else {
                    SynchronizationState::Waiting
                },
                SynchronizationActivity::Observing,
                None,
                None,
                Some(issue.clone()),
            );
        } else if !self.sources.is_empty() && self.sources.len() < 2 {
            self.publish(
                SynchronizationState::Waiting,
                SynchronizationActivity::Observing,
                None,
                None,
                None,
            );
        } else if !self.refreshing_confirmed_update() {
            self.publish(
                SynchronizationState::Idle,
                SynchronizationActivity::None,
                None,
                None,
                None,
            );
        }
    }
    #[cfg(test)]
    async fn process(&mut self, file: File) -> ProcessingOutcome {
        self.process_correlated(file, None).await
    }

    async fn process_correlated(
        &mut self,
        mut file: File,
        correlation: Option<CorrelationReference>,
    ) -> ProcessingOutcome {
        let _sample = crate::performance::Sample::begin("process");
        let item = SynchronizationItem {
            item_id: file.identity.item_id.clone(),
            local_path: file.local.path.clone(),
            display_name: [&file.local.name, &file.remote.name]
                .into_iter()
                .find_map(|name| match name {
                    Evidence::Known(name) if !name.is_empty() => Some(name.clone()),
                    _ => None,
                }),
            remote_id: file.identity.remote_id.clone(),
        };
        let mut outcome = ProcessingOutcome {
            decision: DecisionStatus::InvalidInput,
            results: Vec::new(),
        };
        let admission = self
            .coordinator
            .begin(Phase::Admission, correlation.clone());
        if file.identity.account_id != self.config.roots.account_id
            || file.identity.sync_root_id != self.config.sync_root_id
            || file.environment.local_root.0 != self.config.roots.local_root
            || file.environment.remote_root_id != self.config.roots.remote_root_id
        {
            self.block(item, issue(SynchronizationIssueKind::InvalidInput, false));
            drop(admission);
            self.settle();
            return outcome;
        }
        if file.environment.on_demand != self.on_demand.load(std::sync::atomic::Ordering::Acquire) {
            self.block(
                item,
                issue(
                    SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
                    true,
                ),
            );
            outcome.decision = DecisionStatus::Defer;
            drop(admission);
            self.settle();
            return outcome;
        }
        if !self.initial_sync.admit(&file, &item) {
            self.block(item, issue(SynchronizationIssueKind::Deferred, true));
            outcome.decision = DecisionStatus::Defer;
            drop(admission);
            self.settle();
            return outcome;
        }
        if self.recovery_failed
            || self.blockers.values().any(|(blocked, issue)| {
                same_item(blocked, &item)
                    && matches!(
                        issue.kind,
                        SynchronizationIssueKind::RecoveryRequired
                            | SynchronizationIssueKind::TrashRecoveryRequired
                    )
            })
        {
            outcome.decision = DecisionStatus::Defer;
            drop(admission);
            self.settle();
            return outcome;
        }
        let complete_epoch = match (
            file.observations.local_epoch,
            file.observations.remote_epoch,
            file.observations.local_coverage,
            file.observations.remote_coverage,
        ) {
            (
                Some(local),
                Some(remote),
                ObservationCoverage::Complete,
                ObservationCoverage::Complete,
            ) => Some(local.min(remote)),
            _ => None,
        };
        {
            let _sample = crate::performance::Sample::begin("post_operation_gate_check");
            if self
                .refresh_after
                .is_some_and(|epoch| complete_epoch.is_none_or(|seen| seen < epoch))
                || !self.affected.current(&file, complete_epoch)
            {
                outcome.decision = DecisionStatus::Defer;
                if self.refreshing_confirmed_update() {
                    return outcome;
                }
                // Older queued inputs must not replace the actual failure with another wait.
                if !self.retries.contains(&item) {
                    self.block(
                        item,
                        issue(
                            SynchronizationIssueKind::DeferredFor(
                                SynchronizationWait::FreshObservations,
                            ),
                            true,
                        ),
                    );
                }
                drop(admission);
                self.settle();
                return outcome;
            }
            if let Some(epoch) = self.refresh_after.take() {
                self.affected.advance(epoch);
                self.refresh_wait = None;
            }
        }
        file.initial_association_authorized &= self.config.initial_association_authorized;
        file.environment.trash_propagation_authorized &= self.config.trash_propagation_authorized;
        if !self.retries.ready(&item, &file, std::time::Instant::now()) {
            outcome.decision = DecisionStatus::Defer;
            drop(admission);
            self.settle();
            return outcome;
        }
        if let Some(id) = &file.identity.item_id {
            if self
                .unchanged
                .get(id)
                .is_some_and(|old| same_decision_input(old, &file))
            {
                let _sample = crate::performance::Sample::begin("analysis_reuse");
                self.blockers
                    .retain(|_, (blocked, _)| !same_item(blocked, &item));
                self.pending
                    .retain(|_, pending| !same_item(&pending.item, &item));
                drop(admission);
                self.settle();
                outcome.decision = DecisionStatus::NoOp;
                return outcome;
            }
            self.unchanged.remove(id);
        }
        self.publish(
            SynchronizationState::Running,
            SynchronizationActivity::Analyzing,
            Some(item.clone()),
            None,
            None,
        );
        drop(admission);
        let dispatch = self
            .coordinator
            .begin(Phase::AnalysisDispatch, correlation.clone());
        let (decision, analysis) = self.analyzer_activities.analyze(
            &file,
            item.clone(),
            ActivityContext {
                parent: Some(dispatch.identity.clone()),
                correlation,
            },
        );
        drop(dispatch);
        let correlation = analysis.as_ref().map(|analysis| analysis.correlation());
        if let Some(analysis) = analysis {
            self.status.send_modify(|status| {
                status.work.analysis = Some(SynchronizationAnalysis {
                    item: analysis.analysis.item.display.clone(),
                    kind: analysis.analysis.item.kind,
                    origin: analysis.analysis.item.origin,
                    analyzed_items: analysis.completed_count,
                });
            });
        }
        outcome.decision = decision.status;
        if decision.status == DecisionStatus::NoOp {
            self.retries.resolved(&item);
        }
        if decision.status == DecisionStatus::NoOp && complete_epoch.is_some() {
            if let Some(id) = &file.identity.item_id {
                if self.unchanged.len() >= 100_000 {
                    self.unchanged.clear();
                }
                self.unchanged.insert(id.clone(), file.clone());
            }
        }
        if decision.status == DecisionStatus::Conflict {
            let attributes = analyzer::conflict_attributes(&file);
            let reason = if attributes.is_empty() {
                decision.reason.clone()
            } else {
                attributes.join(", ")
            };
            let coordination = self
                .coordinator
                .begin(Phase::ConflictPersistence, correlation.clone());
            if !self.coordinator.publish_boundary().await {
                return outcome;
            }
            let result = self
                .operation_activities
                .observe_with_context(
                    ActivityContext {
                        parent: Some(coordination.identity.clone()),
                        correlation: correlation.clone(),
                    },
                    self.operator.record_conflict(&file, reason),
                )
                .await;
            drop(coordination);
            if result.is_err() {
                self.block(item, issue(SynchronizationIssueKind::OperationFailed, true));
                self.settle();
                return outcome;
            }
        }
        self.blockers
            .retain(|_, (blocked, _)| !same_item(blocked, &item));
        if decision.status != DecisionStatus::Ready
            && !(decision.status == DecisionStatus::Adopt
                && decision.execution.status == ExecutionStatus::Executable
                && !decision.operations.is_empty())
        {
            let blocker = match decision.status {
                DecisionStatus::NoOp => None,
                DecisionStatus::Adopt => Some(SynchronizationIssueKind::AdoptionRequired),
                DecisionStatus::Conflict => Some(SynchronizationIssueKind::Conflict),
                DecisionStatus::InvalidInput => Some(SynchronizationIssueKind::InvalidInput),
                DecisionStatus::Unsupported => Some(SynchronizationIssueKind::Unsupported(
                    file.environment.projection_issue,
                )),
                _ => Some(if decision.trash_tree_blocked() {
                    SynchronizationIssueKind::TrashRefused
                } else if decision
                    .validation
                    .checks
                    .iter()
                    .any(|check| check.code == "operation.pending")
                {
                    if file.pending_operations.iter().any(|op| {
                        op.state == crate::inventory::models::OperationState::AppliedUnconfirmed
                            && matches!(
                                op.action,
                                OperationAction::RemoveLocal | OperationAction::TrashRemote
                            )
                    }) {
                        SynchronizationIssueKind::TrashRecoveryRequired
                    } else {
                        SynchronizationIssueKind::RecoveryRequired
                    }
                } else {
                    let waits_for = |code| {
                        decision
                            .validation
                            .checks
                            .iter()
                            .any(|check| check.code == code)
                    };
                    match (
                        waits_for("observation.local_absence"),
                        waits_for("observation.remote_absence"),
                    ) {
                        (true, true) => SynchronizationIssueKind::DeferredFor(
                            SynchronizationWait::CompleteObservations,
                        ),
                        (true, false) => SynchronizationIssueKind::DeferredFor(
                            SynchronizationWait::LocalObservation,
                        ),
                        (false, true) => SynchronizationIssueKind::DeferredFor(
                            SynchronizationWait::RemoteObservation,
                        ),
                        _ if decision.changeset.status == analyzer::ComparisonStatus::Blocked
                            && file.baseline.state
                                == crate::inventory::models::BaselineState::Synced =>
                        {
                            SynchronizationIssueKind::DeferredFor(item_verification(
                                &file,
                                &decision.changeset,
                            ))
                        }
                        _ => SynchronizationIssueKind::Deferred,
                    }
                }),
            };
            if let Some(blocker) = blocker {
                self.block(item.clone(), issue(blocker, false));
                if let Some(pending) = self.pending.get_mut(&key(&item)) {
                    pending.missing = missing_evidence(&decision.changeset);
                }
            } else {
                self.pending
                    .retain(|_, pending| !same_item(&pending.item, &item));
            }
            self.settle();
            return outcome;
        }
        self.pending
            .retain(|_, pending| !same_item(&pending.item, &item));
        if decision.execution.status != ExecutionStatus::Executable
            || decision.operations.is_empty()
        {
            self.block(item, issue(SynchronizationIssueKind::InvalidInput, false));
            self.settle();
            return outcome;
        }
        // Partial or unavailable producers suspend dispatch, without changing Analyzer decisions.
        if !self.sources.is_empty()
            && (self.sources.len() < 2 || self.sources.values().any(Option::is_some))
        {
            self.block(
                item,
                issue(
                    SynchronizationIssueKind::DeferredFor(
                        SynchronizationWait::CompleteObservations,
                    ),
                    true,
                ),
            );
            self.settle();
            return outcome;
        }
        let total = decision.operations.len() as u64;
        self.operation_counts.admitted += total;
        let mut dispatched = 0;
        let mut completed = Vec::new();
        let downloads_new_replica = decision
            .operations
            .iter()
            .any(|op| op.action == OperationAction::Download);
        let uploads_new_replica = decision
            .operations
            .iter()
            .any(|op| op.action == OperationAction::Upload);
        let mut registered_remote = false;
        let mut registered_local = false;
        let mut remaining = decision.operations.into_iter();
        while let Some(mut operation) = remaining.next() {
            if file.environment.on_demand
                != self.on_demand.load(std::sync::atomic::Ordering::Acquire)
            {
                self.block(
                    item.clone(),
                    issue(
                        SynchronizationIssueKind::DeferredFor(
                            SynchronizationWait::FreshObservations,
                        ),
                        true,
                    ),
                );
                break;
            }
            if *self.stop.borrow() {
                break;
            }
            if operation
                .depends_on
                .iter()
                .any(|step| !completed.contains(step))
            {
                self.block(
                    item.clone(),
                    issue(SynchronizationIssueKind::InvalidInput, false),
                );
                break;
            }
            let execution_id = match execution_id() {
                Ok(id) => id,
                Err(()) => {
                    self.block(
                        item.clone(),
                        issue(SynchronizationIssueKind::WorkerFailed, false),
                    );
                    break;
                }
            };
            if operation.action == OperationAction::Adopt {
                let selected: Vec<_> = file
                    .association_candidates
                    .iter()
                    .filter(|candidate| {
                        candidate.local.path == operation.local_path
                            && candidate.remote.id == operation.remote_id
                    })
                    .collect();
                if selected.len() == 1 {
                    file.local = selected[0].local.clone();
                    file.remote = selected[0].remote.clone();
                    file.identity.remote_id = file.remote.id.clone();
                    file.identity.local_identity = file.local.identity.clone();
                }
            }
            if file.identity.item_id.is_none()
                && matches!(
                    operation.action,
                    OperationAction::RegisterIdentity | OperationAction::Adopt
                )
                && file.registration_id.as_ref() == Some(&operation.item_ref)
            {
                file.identity.item_id = Some(operation.item_ref.clone());
                file.inventory_revision = Some(0);
            }
            // Refresh command preconditions only from verified receipts of earlier steps.
            operation.local_path = file.local.path.clone();
            if matches!(
                operation.action,
                OperationAction::UpdateRemoteContent | OperationAction::UpdateLocalContent
            ) {
                if let Evidence::Known(name) = &file.local.name {
                    operation.name = Some(name.clone());
                }
            }
            operation.remote_id = file.identity.remote_id.clone();
            if let Some(preconditions) = &mut operation.preconditions {
                preconditions.observed_remote_version = match file.remote.version {
                    Evidence::Known(version) => Some(version),
                    _ => None,
                };
            }
            let registers_remote_download = downloads_new_replica
                && operation.action == OperationAction::RegisterIdentity
                && file.identity.remote_id.is_some();
            let registers_local_upload = uploads_new_replica
                && operation.action == OperationAction::RegisterIdentity
                && file.identity.remote_id.is_none()
                && matches!(file.local.identity, Evidence::Known(_));
            let internal_registration = registers_remote_download || registers_local_upload;
            let rename = match operation.action {
                OperationAction::RenameRemote => {
                    Some((SynchronizationRenameOrigin::Local, &file.remote.name))
                }
                OperationAction::RenameLocal => {
                    Some((SynchronizationRenameOrigin::Remote, &file.local.name))
                }
                _ => None,
            }
            .and_then(|(origin, previous)| match (previous, &operation.name) {
                (Evidence::Known(previous_name), Some(new_name)) => Some(SynchronizationRename {
                    origin,
                    previous_name: previous_name.clone(),
                    new_name: new_name.clone(),
                }),
                _ => None,
            });
            let movement = match (operation.action, &file.local.parent) {
                (OperationAction::MoveRemote, Evidence::Known(destination)) => {
                    match &file.environment.destination_local_parent {
                        Evidence::Known(source) => Some(SynchronizationMove {
                            origin: SynchronizationMoveOrigin::Local,
                            source_parent: source.clone(),
                            destination_parent: destination.clone(),
                        }),
                        _ => None,
                    }
                }
                (OperationAction::MoveLocal, Evidence::Known(source)) => operation
                    .parent
                    .as_ref()
                    .map(|destination| SynchronizationMove {
                        origin: SynchronizationMoveOrigin::Remote,
                        source_parent: source.clone(),
                        destination_parent: destination.clone(),
                    }),
                _ => None,
            };
            let workspace_shortcut = match operation.action {
                OperationAction::CreateLocalShortcut => Some(WorkspaceShortcutActivity::Create),
                OperationAction::RenameLocal
                | OperationAction::MoveLocal
                | OperationAction::ConfirmBaseline
                    if file.baseline.projection
                        == Some(
                            crate::inventory::models::ProjectionKind::GoogleWorkspaceShortcut,
                        ) =>
                {
                    Some(WorkspaceShortcutActivity::Update)
                }
                _ => None,
            };
            let public_operation = SynchronizationOperation {
                workspace_shortcut,
                movement,
                trash: match operation.action {
                    OperationAction::RemoveLocal => Some(SynchronizationTrashDestination::Local),
                    OperationAction::TrashRemote => Some(SynchronizationTrashDestination::Remote),
                    _ => None,
                },
                directory_creation: match operation.action {
                    OperationAction::CreateLocalDirectory => {
                        Some(SynchronizationDirectoryDestination::Local)
                    }
                    OperationAction::CreateRemoteDirectory => {
                        Some(SynchronizationDirectoryDestination::Remote)
                    }
                    _ => None,
                },
                rename,
                id: execution_id.0.clone(),
                newly_observed_remote: registered_remote
                    && operation.action == OperationAction::Download,
                newly_observed_local: registered_local
                    && operation.action == OperationAction::Upload,
                updates_local_content: operation.action == OperationAction::UpdateLocalContent,
                updates_remote_content: operation.action == OperationAction::UpdateRemoteContent,
                item_id: operation.item_ref.clone(),
                display_name: operation.name.clone().or_else(|| match &file.remote.name {
                    Evidence::Known(name) => Some(name.clone()),
                    _ => None,
                }),
            };
            if !internal_registration {
                self.publish_execution(
                    if workspace_shortcut.is_some() {
                        SynchronizationActivity::ProjectingWorkspace
                    } else {
                        activity(operation.action)
                    },
                    &item,
                    &public_operation,
                    completed.len() as u64,
                    total,
                );
            }
            let execution = self.coordinator.begin_with_dispatch(
                Phase::Execution,
                correlation.clone(),
                Some(consolidation::Dispatch {
                    id: execution_id.clone(),
                    action: operation.action,
                    item: item.clone(),
                    kind: match file.local.kind {
                        Evidence::Known(kind) => Some(kind),
                        _ => None,
                    },
                    outcome: None,
                }),
            );
            dispatched += 1;
            self.operation_counts.dispatched += 1;
            self.coordinator.update(
                self,
                Some(Plan {
                    item: item.clone(),
                    total: total as usize,
                    confirmed: completed.len(),
                    executing_step: operation.step,
                    awaiting_execution: remaining.len(),
                    awaiting_dependency: remaining
                        .as_slice()
                        .iter()
                        .filter(|op| {
                            op.depends_on
                                .iter()
                                .any(|dependency| !completed.contains(dependency))
                        })
                        .count(),
                    remaining_steps: remaining
                        .as_slice()
                        .iter()
                        .take(consolidation::DETAIL_LIMIT)
                        .map(|op| {
                            (
                                op.step,
                                op.depends_on
                                    .iter()
                                    .take(consolidation::DETAIL_LIMIT)
                                    .copied()
                                    .collect(),
                            )
                        })
                        .collect(),
                }),
            );
            if !self.coordinator.publish_boundary().await {
                break;
            }
            let step = operation.step;
            let expected_id = execution_id.clone();
            let expected_item = operation.item_ref.clone();
            let expected_action = operation.action;
            let source_path = file.local.path.clone();
            let result = self
                .operation_activities
                .observe_with_context(
                    ActivityContext {
                        parent: Some(execution.identity.clone()),
                        correlation: correlation.clone(),
                    },
                    self.operator.execute_controlled(
                        ExecuteOperationRequest {
                            operation,
                            execution_id,
                            expected_revision: file.inventory_revision,
                            identity: file.identity.clone(),
                            local: file.local.clone(),
                            remote: file.remote.clone(),
                            completed_steps: completed.clone(),
                        },
                        self.observations.guard(&file),
                    ),
                )
                .await;
            let confirmed = result.operation_id == expected_id
                && result.item_id == expected_item
                && result.action == expected_action
                && result.status == OperationResultStatus::Succeeded
                && result.effect.as_ref().is_some_and(|effect| effect.verified)
                && result.inventory_write.as_ref().is_some_and(|write| {
                    write.status == WriteStatus::Written
                        && write
                            .revision
                            .is_some_and(|revision| revision > file.inventory_revision.unwrap_or(0))
                });
            execution.finish_dispatch(confirmed, result.status);
            if confirmed {
                self.retries.resolved(&item);
                self.operation_counts.confirmed += 1;
                if let Some(effect) = &result.effect {
                    if let Some(local) = &effect.local {
                        file.local = local.clone();
                        file.identity.local_identity = local.identity.clone();
                    }
                    if let Some(remote) = &effect.remote {
                        file.remote = remote.clone();
                    }
                    if effect.remote_id.is_some() {
                        file.identity.remote_id = effect.remote_id.clone();
                    }
                }
                file.inventory_revision = result
                    .inventory_write
                    .as_ref()
                    .and_then(|write| write.revision);
                registered_remote |= registers_remote_download;
                registered_local |= registers_local_upload;
                completed.push(step);
                if expected_action != OperationAction::RegisterIdentity {
                    let epoch = self
                        .capture_epoch
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                        + 1;
                    if file.observations.local_epoch.is_some()
                        && file.observations.remote_epoch.is_some()
                    {
                        let scoped = matches!(
                            expected_action,
                            OperationAction::Download
                                | OperationAction::Upload
                                | OperationAction::UpdateLocalContent
                                | OperationAction::UpdateRemoteContent
                                | OperationAction::CreateLocalDirectory
                                | OperationAction::CreateRemoteDirectory
                                | OperationAction::CreateLocalShortcut
                                | OperationAction::CreatePlaceholder
                                | OperationAction::Materialize
                        )
                        .then(|| result.effect.as_ref())
                        .flatten()
                        .and_then(|effect| {
                            refresh::Dependencies::for_effect(expected_item, effect).map(
                                |dependencies| {
                                    if expected_action == OperationAction::Materialize {
                                        dependencies.include_source_path(source_path.clone())
                                    } else {
                                        dependencies
                                    }
                                },
                            )
                        });
                        if let Some(dependencies) = scoped {
                            self.affected.record(epoch, dependencies);
                        } else {
                            self.wait_for_refresh(epoch);
                        }
                    }
                    let _refresh = self.coordinator.begin(Phase::Refresh, correlation.clone());
                    self.local_refresh.notify_one();
                    self.remote_refresh.notify_one();
                }
            } else {
                self.operation_counts.unconfirmed += 1;
                let kind = match result.status {
                    OperationResultStatus::Unconfirmed => {
                        SynchronizationIssueKind::RecoveryRequired
                    }
                    OperationResultStatus::Skipped => SynchronizationIssueKind::PreconditionFailed,
                    OperationResultStatus::Succeeded => SynchronizationIssueKind::RecoveryRequired,
                    OperationResultStatus::Failed => SynchronizationIssueKind::OperationFailed,
                };
                let epoch = self
                    .capture_epoch
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    + 1;
                if file.observations.local_epoch.is_some()
                    && file.observations.remote_epoch.is_some()
                {
                    self.wait_for_refresh(epoch);
                }
                self.local_refresh.notify_one();
                self.remote_refresh.notify_one();
                // Only a proven non-applied cancellation is an ordinary refresh wait.
                // A staged or otherwise uncertain effect still requires recovery attention.
                let invalidated = result.status == OperationResultStatus::Failed
                    && result
                        .error
                        .as_ref()
                        .is_some_and(|error| error.code == "ObservationInvalidated");
                let kind = if invalidated {
                    SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations)
                } else if public_operation.trash.is_some() {
                    match kind {
                        SynchronizationIssueKind::RecoveryRequired => {
                            SynchronizationIssueKind::TrashRecoveryRequired
                        }
                        _ => SynchronizationIssueKind::TrashRefused,
                    }
                } else {
                    kind
                };
                if invalidated {
                    self.retries.resolved(&item);
                }
                if !invalidated
                    && matches!(
                        result.status,
                        OperationResultStatus::Failed | OperationResultStatus::Skipped
                    )
                {
                    self.retries.failed(
                        &item,
                        &file,
                        result.error.as_ref().is_some_and(|error| error.retryable),
                        std::time::Instant::now(),
                    );
                }
                self.block(
                    item.clone(),
                    issue(
                        kind,
                        !matches!(
                            kind,
                            SynchronizationIssueKind::RecoveryRequired
                                | SynchronizationIssueKind::TrashRecoveryRequired
                        ) && result.error.as_ref().is_some_and(|error| error.retryable),
                    ),
                );
            }
            outcome.results.push(result);
            if confirmed && !internal_registration {
                self.publish_execution(
                    SynchronizationActivity::Applying,
                    &item,
                    &public_operation,
                    completed.len() as u64,
                    total,
                );
            }
            if !confirmed {
                break;
            }
        }
        self.operation_counts.abandoned_before_dispatch += total - dispatched;
        if !*self.stop.borrow() {
            self.settle();
        } else {
            self.coordinator.update(self, None);
        }
        outcome
    }
}
// Audit provenance advances independently of the Analyzer's decision inputs.
fn same_decision_input(a: &File, b: &File) -> bool {
    a.identity == b.identity
        && a.registration_id == b.registration_id
        && a.local == b.local
        && a.remote == b.remote
        && a.baseline == b.baseline
        && a.environment == b.environment
        && a.observations.local_coverage == b.observations.local_coverage
        && a.observations.remote_coverage == b.observations.remote_coverage
        && a.inventory_lookup == b.inventory_lookup
        && a.inventory_revision == b.inventory_revision
        && a.pending_operations == b.pending_operations
        && a.prior_conflict == b.prior_conflict
        && a.initial_association_authorized == b.initial_association_authorized
        && a.association_candidates == b.association_candidates
}

fn activity(action: OperationAction) -> SynchronizationActivity {
    match action {
        OperationAction::Upload | OperationAction::UpdateRemoteContent => {
            SynchronizationActivity::Uploading
        }
        OperationAction::Download
        | OperationAction::UpdateLocalContent
        | OperationAction::Materialize => SynchronizationActivity::Downloading,
        OperationAction::RenameRemote | OperationAction::RenameLocal => {
            SynchronizationActivity::Renaming
        }
        OperationAction::MoveRemote | OperationAction::MoveLocal => SynchronizationActivity::Moving,
        OperationAction::CreateLocalDirectory | OperationAction::CreateRemoteDirectory => {
            SynchronizationActivity::CreatingDirectory
        }
        OperationAction::RemoveLocal => SynchronizationActivity::TrashingLocal,
        OperationAction::TrashRemote => SynchronizationActivity::TrashingRemote,
        _ => SynchronizationActivity::Applying,
    }
}
fn item_verification(file: &File, changeset: &analyzer::Changeset) -> SynchronizationWait {
    let (mut local, mut remote) = (false, false);
    for evidence in changeset.attributes.values() {
        local |= evidence.local.status == analyzer::ChangeStatus::Indeterminate;
        remote |= evidence.remote.status == analyzer::ChangeStatus::Indeterminate;
    }
    let source = match (local, remote) {
        (true, false) => SynchronizationVerificationSource::Local,
        (false, true) => SynchronizationVerificationSource::Remote,
        (true, true) => SynchronizationVerificationSource::Both,
        (false, false) => SynchronizationVerificationSource::Unspecified,
    };
    let confirmed_action = file
        .pending_operations
        .iter()
        .filter(|op| op.state == crate::inventory::models::OperationState::Confirmed)
        .max_by_key(|op| op.updated_at.unix_millis)
        .and_then(|op| match op.action {
            OperationAction::Download => Some(SynchronizationConfirmedAction::Download),
            OperationAction::Upload => Some(SynchronizationConfirmedAction::Upload),
            OperationAction::CreateLocalDirectory => {
                Some(SynchronizationConfirmedAction::CreateLocalDirectory)
            }
            OperationAction::CreateRemoteDirectory => {
                Some(SynchronizationConfirmedAction::CreateRemoteDirectory)
            }
            _ => None,
        });
    SynchronizationWait::ItemVerification {
        source,
        confirmed_action,
    }
}
fn issue(kind: SynchronizationIssueKind, retryable: bool) -> SynchronizationIssue {
    SynchronizationIssue { kind, retryable }
}
fn is_failure(kind: SynchronizationIssueKind) -> bool {
    matches!(
        kind,
        SynchronizationIssueKind::InvalidInput
            | SynchronizationIssueKind::OperationFailed
            | SynchronizationIssueKind::WorkerFailed
    )
}
pub(crate) fn timestamp() -> DateTime {
    DateTime {
        unix_millis: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(i64::MAX as u128) as i64,
    }
}
fn execution_id() -> Result<Id, ()> {
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|_| ())?;
    Ok(Id(bytes.iter().map(|byte| format!("{byte:02x}")).collect()))
}
#[cfg(test)]
mod tests;

fn key(item: &SynchronizationItem) -> SynchronizationItem {
    if item.item_id.is_some() {
        SynchronizationItem {
            item_id: item.item_id.clone(),
            local_path: None,
            display_name: None,
            remote_id: None,
        }
    } else if item.remote_id.is_some() {
        SynchronizationItem {
            item_id: None,
            local_path: None,
            display_name: None,
            remote_id: item.remote_id.clone(),
        }
    } else {
        SynchronizationItem {
            display_name: None,
            ..item.clone()
        }
    }
}

pub(crate) fn same_item(a: &SynchronizationItem, b: &SynchronizationItem) -> bool {
    if let (Some(a), Some(b)) = (&a.item_id, &b.item_id) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (&a.remote_id, &b.remote_id) {
        return a == b;
    }
    matches!((&a.local_path,&b.local_path),(Some(a),Some(b)) if a==b)
}

fn missing_evidence(changeset: &analyzer::Changeset) -> Vec<SynchronizationMissingEvidence> {
    let mut missing = Vec::new();
    for (attribute, pair) in &changeset.attributes {
        let attribute = match attribute {
            analyzer::AttributeName::Existence => SynchronizationAttribute::Existence,
            analyzer::AttributeName::Kind => SynchronizationAttribute::Kind,
            analyzer::AttributeName::Content => SynchronizationAttribute::Content,
            analyzer::AttributeName::Name => SynchronizationAttribute::Name,
            analyzer::AttributeName::Parent => SynchronizationAttribute::Parent,
            analyzer::AttributeName::Trashed => SynchronizationAttribute::Trashed,
        };
        for (source, evidence) in [
            (SynchronizationVerificationSource::Local, &pair.local),
            (SynchronizationVerificationSource::Remote, &pair.remote),
        ] {
            if evidence.status == analyzer::ChangeStatus::Indeterminate {
                missing.push(SynchronizationMissingEvidence { source, attribute });
            }
        }
    }
    missing
}
