//! Coordination tests use the real pure Analyzer and controlled Operator receipts.
use super::analyzer::tests::fixture;
use super::*;
use crate::{
    inventory::models::InventoryWriteResult,
    models::{Checksum, ProviderId, RemoteId, SyncRootId},
};
use operations::{
    models::{AppliedEffect, OperationFailure, OperationResult},
    OperationFuture,
};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::Notify;
#[derive(Default)]
pub(super) struct Calls {
    requests: Mutex<Vec<ExecuteOperationRequest>>,
}
struct MockOperator {
    calls: Arc<Calls>,
    outcome: OperationResultStatus,
    pause: Option<Arc<Pause>>,
    panic: bool,
}
#[derive(Default)]
struct Pause {
    started: Notify,
    release: Notify,
    hold_persistence: bool,
    persistence_started: Notify,
    persistence_release: Notify,
}
impl Operator for MockOperator {
    fn recover_with<'a>(
        &'a self,
        _: operations::RecoveryObserver<'a>,
    ) -> operations::RecoveryFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn execute<'a>(&'a self, r: ExecuteOperationRequest) -> OperationFuture<'a> {
        Box::pin(async move {
            self.calls.requests.lock().unwrap().push(r.clone());
            if self.panic {
                panic!("isolated executor panic");
            }
            if let Some(pause) = &self.pause {
                operations::test_response(
                    &r,
                    async {
                        pause.started.notify_one();
                        pause.release.notified().await;
                    },
                    async {
                        if pause.hold_persistence {
                            pause.persistence_started.notify_one();
                            pause.persistence_release.notified().await;
                        }
                    },
                )
                .await;
            }
            let mut remote = r.remote.clone();
            let mut local = r.local.clone();
            if r.operation.action != OperationAction::ConfirmBaseline {
                if let Evidence::Known(version) = &mut remote.version {
                    *version += 1;
                }
            }
            if r.operation.action == OperationAction::Upload {
                remote.state = crate::models::FileState::Present;
                remote.id = Some(crate::models::RemoteId(format!(
                    "created-{}",
                    r.operation.item_ref.0
                )));
                remote.version = Evidence::Known(1);
            }
            let remote_id = remote.id.clone();
            match r.operation.action {
                OperationAction::UpdateRemoteContent => {
                    remote.checksum = local.checksum.clone();
                    remote.size = local.size.clone();
                }
                OperationAction::RenameRemote => {
                    remote.name = Evidence::Known(r.operation.name.clone().unwrap())
                }
                OperationAction::RenameLocal => {
                    local.name = Evidence::Known(r.operation.name.clone().unwrap());
                    local.path = Some(
                        local
                            .path
                            .unwrap()
                            .with_file_name(r.operation.name.as_ref().unwrap()),
                    );
                }
                OperationAction::MoveLocal => {
                    local.parent = Evidence::Known(r.operation.parent.clone().unwrap());
                    local.path = Some(
                        r.operation
                            .parent
                            .as_ref()
                            .unwrap()
                            .join(local.path.as_ref().unwrap().file_name().unwrap()),
                    );
                }
                _ => {}
            }
            OperationResult {
                operation_id: r.execution_id,
                item_id: r.operation.item_ref,
                action: r.operation.action,
                status: self.outcome,
                effect: Some(AppliedEffect {
                    local: Some(local),
                    remote: Some(remote),
                    remote_id,
                    verified: self.outcome == OperationResultStatus::Succeeded,
                }),
                completed_at: Some(timestamp()),
                error: if self.outcome == OperationResultStatus::Succeeded {
                    None
                } else {
                    Some(OperationFailure {
                        code: "Test".into(),
                        retryable: false,
                        message: "Controlled failure".into(),
                    })
                },
                inventory_write: Some(InventoryWriteResult {
                    status: WriteStatus::Written,
                    revision: Some(r.expected_revision.unwrap() + 3),
                    recorded_at: timestamp(),
                }),
            }
        })
    }
}
fn config() -> OrchestratorConfig {
    let f = fixture();
    OrchestratorConfig {
        verified_portal_root: false,
        preferences: crate::SynchronizationPreferences {
            confirm_deletions: false,
            ..Default::default()
        },
        expected_root_identity: None,
        trash_propagation_authorized: false,
        initial_association_authorized: false,
        roots: StartSynchronizationRequest {
            max_concurrent_operations: std::num::NonZeroUsize::MIN,
            on_demand: false,
            account_id: f.identity.account_id,
            local_root: f.environment.local_root.0,
            remote_root_id: f.environment.remote_root_id,
        },
        sync_root_id: SyncRootId("root-a".into()),
        provider_id: ProviderId("google".into()),
    }
}
pub(super) fn mock(outcome: OperationResultStatus) -> (Box<dyn Operator>, Arc<Calls>) {
    let calls = Arc::new(Calls::default());
    (
        Box::new(MockOperator {
            calls: calls.clone(),
            outcome,
            pause: None,
            panic: false,
        }),
        calls,
    )
}
pub(super) fn direct(operator: Box<dyn Operator>) -> (Orchestrator, watch::Sender<bool>) {
    let config = config();
    let (status, _) = watch::channel(SynchronizationStatus::new(
        config.roots.account_id.clone(),
        SynchronizationState::Waiting,
    ));
    let (stop, rx) = watch::channel(false);
    (
        Orchestrator {
            consent: Default::default(),
            demands: Default::default(),
            on_demand: Arc::new(std::sync::atomic::AtomicBool::new(config.roots.on_demand)),
            initial_sync: super::initial_sync::InitialSync::default(),
            observations: Arc::default(),
            admission: Default::default(),
            audits: Default::default(),
            operation_counts: Default::default(),
            coordinator: crate::orchestrator::Coordinator::new(&config),
            analyzer_activities: super::AnalyzerInbox::new(crate::activity::Scope {
                account: config.roots.account_id.clone(),
                root: config.sync_root_id.clone(),
            }),
            operation_activities: super::OperationsInbox::disabled(),
            _writer: None,
            capture_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            local_refresh: Arc::new(Notify::new()),
            remote_refresh: Arc::new(Notify::new()),
            config,
            operator: Arc::from(operator),
            queued: Default::default(),
            active_items: Default::default(),
            effects: Default::default(),
            status,
            stop: rx,
            blockers: BTreeMap::new(),
            pending: BTreeMap::new(),
            sources: BTreeMap::new(),
            scanning_sources: BTreeSet::new(),
            recovery_failed: false,
            complete_captures: BTreeMap::new(),
            refresh_after: None,
            refresh_wait: None,
            affected: Default::default(),
            unchanged: BTreeMap::new(),
            reconciliation: Default::default(),
            retries: Default::default(),
        },
        stop,
    )
}
pub(super) fn changed_file() -> File {
    let mut f = fixture();
    f.local.checksum = Evidence::Known(Checksum {
        algorithm: "sha256".into(),
        value: "new-content".into(),
    });
    f.local.name = Evidence::Known("renamed.txt".into());
    f
}
#[tokio::test]
async fn executes_in_order_and_refreshes_verified_versions_and_revisions() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let outcome = worker.process(changed_file()).await;
    assert_eq!(outcome.decision, DecisionStatus::Ready);
    assert_eq!(outcome.results.len(), 2);
    let calls = calls.requests.lock().unwrap();
    assert_eq!(calls[0].operation.action, OperationAction::RenameRemote);
    assert_eq!(
        calls[1].operation.action,
        OperationAction::UpdateRemoteContent
    );
    assert_eq!(calls[1].operation.depends_on, vec![1]);
    assert_eq!(calls[1].completed_steps, vec![1]);
    assert_eq!(calls[1].expected_revision, Some(7));
    assert_eq!(
        calls[1]
            .operation
            .preconditions
            .as_ref()
            .unwrap()
            .observed_remote_version,
        Some(9)
    );
    assert_ne!(calls[0].execution_id, calls[1].execution_id);
    assert_eq!(worker.status.borrow().state, SynchronizationState::Idle);
}

#[tokio::test]
async fn baseline_confirmation_does_not_advance_replica_epoch_or_refresh_remote() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut file = fixture();
    file.environment.local_replacement = Evidence::Known(true);
    file.environment.destination_local_parent = file.local.parent.clone();
    file.environment.destination_remote_parent_id = Evidence::Known(RemoteId("parent-a".into()));
    file.observations.local_epoch = Some(0);
    file.observations.remote_epoch = Some(0);
    let result = worker.process(file).await;
    assert_eq!(result.decision, DecisionStatus::Ready);
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
    assert_eq!(
        calls.requests.lock().unwrap()[0].operation.action,
        OperationAction::ConfirmBaseline
    );
    assert_eq!(
        worker
            .capture_epoch
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    assert!(worker.refresh_after.is_none());
    assert!(
        tokio::time::timeout(Duration::from_millis(1), worker.remote_refresh.notified())
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), worker.local_refresh.notified())
            .await
            .is_ok()
    );
}
#[tokio::test]
async fn blocked_decisions_do_not_execute_or_create_baselines() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    assert_eq!(
        worker.process(fixture()).await.decision,
        DecisionStatus::NoOp
    );
    let mut incomplete = fixture();
    incomplete.remote.checksum = Evidence::NotCollected;
    assert_eq!(
        worker.process(incomplete).await.decision,
        DecisionStatus::Defer
    );
    let mut conflict = changed_file();
    conflict.remote.checksum = Evidence::Known(Checksum {
        algorithm: "sha256".into(),
        value: "different".into(),
    });
    assert_eq!(
        worker.process(conflict).await.decision,
        DecisionStatus::Conflict
    );
    assert!(calls.requests.lock().unwrap().is_empty());
    assert_eq!(
        worker.status.borrow().issue.as_ref().unwrap().kind,
        SynchronizationIssueKind::OperationFailed
    );
}
#[tokio::test]
async fn failures_and_uncertain_effects_block_remaining_plan_steps() {
    for status in [
        OperationResultStatus::Failed,
        OperationResultStatus::Unconfirmed,
        OperationResultStatus::Skipped,
    ] {
        let (operator, calls) = mock(status);
        let (mut worker, _stop) = direct(operator);
        let outcome = worker.process(changed_file()).await;
        assert_eq!(outcome.results.len(), 1);
        assert_eq!(calls.requests.lock().unwrap().len(), 1);
        assert_eq!(
            worker.status.borrow().issue.as_ref().unwrap().kind,
            match status {
                OperationResultStatus::Failed => SynchronizationIssueKind::OperationFailed,
                OperationResultStatus::Unconfirmed => SynchronizationIssueKind::RecoveryRequired,
                _ => SynchronizationIssueKind::PreconditionFailed,
            }
        );
    }
}
#[tokio::test]
async fn scope_mismatch_never_reaches_the_operator() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut f = changed_file();
    f.identity.account_id.0 = "other".into();
    assert_eq!(
        worker.process(f).await.decision,
        DecisionStatus::InvalidInput
    );
    assert!(calls.requests.lock().unwrap().is_empty());
    assert_eq!(worker.status.borrow().state, SynchronizationState::Failed);
}
#[tokio::test]
async fn another_items_noop_does_not_hide_an_unresolved_blocker() {
    let (operator, _) = mock(OperationResultStatus::Unconfirmed);
    let (mut worker, _stop) = direct(operator);
    worker.process(changed_file()).await;
    let mut another = fixture();
    another.identity.item_id = Some(crate::models::ItemId("another".into()));
    worker.process(another).await;
    assert_eq!(
        worker.status.borrow().issue.as_ref().unwrap().kind,
        SynchronizationIssueKind::RecoveryRequired
    );
}
#[tokio::test]
async fn stop_finishes_the_current_operation_but_never_starts_its_dependent_step() {
    let calls = Arc::new(Calls::default());
    let pause = Arc::new(Pause::default());
    let handle = start(
        config(),
        Box::new(MockOperator {
            calls: calls.clone(),
            outcome: OperationResultStatus::Succeeded,
            pause: Some(pause.clone()),
            panic: false,
        }),
        Arc::new(RwLock::new(())),
        2,
    );
    handle.submit(changed_file()).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), pause.started.notified())
        .await
        .unwrap();
    let stop = handle.stop();
    tokio::pin!(stop);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut stop)
            .await
            .is_err()
    );
    pause.release.notify_one();
    let status = stop.await;
    assert_eq!(status.state, SynchronizationState::Stopped);
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
    assert_eq!(
        handle.submit(fixture()).await.unwrap_err(),
        SynchronizationErrorKind::Stopped
    );
}
#[tokio::test]
async fn worker_panic_publishes_failure_and_releases_waiters() {
    let handle = start(
        config(),
        Box::new(MockOperator {
            calls: Arc::new(Calls::default()),
            outcome: OperationResultStatus::Succeeded,
            pause: None,
            panic: true,
        }),
        Arc::new(RwLock::new(())),
        1,
    );
    let mut subscription = handle.subscribe();
    handle.submit(changed_file()).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if subscription.current().state == SynchronizationState::Failed {
                break;
            }
            if subscription.changed().await.is_none() {
                break;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        subscription.current().issue.unwrap().kind,
        SynchronizationIssueKind::WorkerFailed
    );
    assert_eq!(handle.stop().await.state, SynchronizationState::Failed);
    let public = crate::sync_view::project_root(&handle.snapshot(), None);
    assert!(public.actions.is_empty());
    assert_eq!(public.state.summary, crate::sync_view::Summary::Unavailable);
    assert!(public.state.attention.failures > 0);
    assert!(public
        .recent
        .iter()
        .any(|r| r.outcome == crate::sync_view::Outcome::Interrupted));
}

#[tokio::test]
async fn successful_receipt_without_persistence_or_with_a_crossed_identity_cannot_advance() {
    struct InvalidReceipt {
        inner: MockOperator,
        crossed: bool,
    }
    impl Operator for InvalidReceipt {
        fn recover_with<'a>(
            &'a self,
            checking: operations::RecoveryObserver<'a>,
        ) -> operations::RecoveryFuture<'a> {
            self.inner.recover_with(checking)
        }
        fn execute<'a>(&'a self, r: ExecuteOperationRequest) -> OperationFuture<'a> {
            Box::pin(async move {
                let mut result = self.inner.execute(r).await;
                if self.crossed {
                    result.item_id = crate::models::ItemId("other-item".into());
                } else {
                    result.inventory_write.as_mut().unwrap().status = WriteStatus::Unavailable;
                }
                result
            })
        }
    }
    for crossed in [true, false] {
        let calls = Arc::new(Calls::default());
        let (mut worker, _stop) = direct(Box::new(InvalidReceipt {
            inner: MockOperator {
                calls: calls.clone(),
                outcome: OperationResultStatus::Succeeded,
                pause: None,
                panic: false,
            },
            crossed,
        }));
        let result = worker.process(changed_file()).await;
        assert_eq!(result.results.len(), 1);
        assert_eq!(calls.requests.lock().unwrap().len(), 1);
        assert_eq!(
            worker.status.borrow().issue.as_ref().unwrap().kind,
            SynchronizationIssueKind::RecoveryRequired
        );
    }
}
#[tokio::test]
async fn queue_backpressure_is_bounded_and_the_operation_lease_excludes_removal() {
    let calls = Arc::new(Calls::default());
    let pause = Arc::new(Pause::default());
    let ownership = Arc::new(RwLock::new(()));
    let handle = start(
        config(),
        Box::new(MockOperator {
            calls,
            outcome: OperationResultStatus::Succeeded,
            pause: Some(pause.clone()),
            panic: false,
        }),
        ownership.clone(),
        1,
    );
    let mut file = changed_file();
    file.local.name = fixture().local.name;
    handle.submit(file.clone()).await.unwrap();
    pause.started.notified().await;
    assert!(ownership.clone().try_write_owned().is_err());
    let _demand = handle.demand(file.identity.item_id.clone().unwrap());
    // Explicit demand wakes evidence intake with occupied slots. Backpressure begins at
    // the bounded plan queue, then the bounded producer channel.
    for index in 0..QUEUE_CAPACITY {
        let mut queued = file.clone();
        queued.identity.item_id = Some(crate::models::ItemId(format!("queued-{index}")));
        handle.submit(queued).await.unwrap();
    }
    consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.queued_plans == QUEUE_CAPACITY
    })
    .await;
    handle.submit(file).await.unwrap();
    let third = handle.submit(fixture());
    tokio::pin!(third);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut third)
            .await
            .is_err()
    );
    let stopping = handle.stop();
    tokio::pin!(stopping);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut stopping)
            .await
            .is_err()
    );
    pause.release.notify_one();
    stopping.await;
    assert_eq!(third.await.unwrap_err(), SynchronizationErrorKind::Stopped);
    assert!(ownership.try_write_owned().is_ok());
}
#[tokio::test]
async fn refreshed_same_item_identity_cannot_clear_uncertainty_after_a_path_change() {
    let (operator, calls) = mock(OperationResultStatus::Unconfirmed);
    let (mut worker, _stop) = direct(operator);
    worker.process(changed_file()).await;
    let mut refreshed = fixture();
    refreshed.local.path = Some("moved/file.txt".into());
    assert_eq!(
        worker.process(refreshed).await.decision,
        DecisionStatus::Defer
    );
    assert_eq!(
        worker.status.borrow().issue.as_ref().unwrap().kind,
        SynchronizationIssueKind::RecoveryRequired
    );
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn correlation_to_a_known_item_does_not_leave_a_phantom_anonymous_blocker() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut untracked = fixture();
    untracked.identity.item_id = None;
    untracked.inventory_lookup = crate::inventory::models::InventoryLookupStatus::NotFound;
    untracked.inventory_revision = None;
    untracked.baseline = crate::inventory::models::Baseline::never_synced();
    assert_eq!(
        worker.process(untracked).await.decision,
        DecisionStatus::Defer
    );
    assert_eq!(
        worker.process(fixture()).await.decision,
        DecisionStatus::NoOp
    );
    assert!(worker.blockers.is_empty());
}

#[tokio::test]
async fn incomplete_sources_suspend_dispatch_until_fresh_complete_observations() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    worker.sources.insert(Source::Local, None);
    worker.sources.insert(
        Source::Remote,
        Some(issue(SynchronizationIssueKind::Deferred, true)),
    );
    assert_eq!(
        worker.process(changed_file()).await.decision,
        DecisionStatus::Ready
    );
    assert!(calls.requests.lock().unwrap().is_empty());
    assert_eq!(worker.status.borrow().state, SynchronizationState::Waiting);
    worker.sources.insert(Source::Remote, None);
    assert_eq!(worker.process(changed_file()).await.results.len(), 2);
    assert_eq!(calls.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn unavailable_recovery_inventory_blocks_dispatch_before_any_analysis_plan_executes() {
    struct Unavailable;
    impl Operator for Unavailable {
        fn recover_with<'a>(
            &'a self,
            _: operations::RecoveryObserver<'a>,
        ) -> operations::RecoveryFuture<'a> {
            Box::pin(async {
                Err(operations::models::OperatorError {
                    code: OperatorErrorKind::Unavailable,
                    detail: None,
                    retryable: false,
                    effect: operations::models::ExecutionEffect::NotApplied,
                })
            })
        }
        fn execute<'a>(&'a self, _: ExecuteOperationRequest) -> OperationFuture<'a> {
            Box::pin(async { panic!("unreadable recovery state must prevent dispatch") })
        }
    }
    let handle = start(
        config(),
        Box::new(Unavailable),
        Arc::new(RwLock::new(())),
        2,
    );
    let mut subscription = handle.subscribe();
    handle.submit(changed_file()).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if subscription
                .current()
                .issue
                .as_ref()
                .is_some_and(|issue| issue.kind == SynchronizationIssueKind::RecoveryRequired)
            {
                break;
            }
            subscription.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(handle.stop().await.state, SynchronizationState::Stopped);
}

#[tokio::test]
async fn committed_effects_require_new_reads_of_both_sides_before_reusing_input() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut file = changed_file();
    file.observations.local_generation = Some(10);
    file.observations.remote_generation = Some(20);
    file.observations.local_epoch = Some(0);
    file.observations.remote_epoch = Some(0);
    assert!(!worker.process(file.clone()).await.results.is_empty());
    let count = calls.requests.lock().unwrap().len();
    assert_eq!(
        worker.process(file.clone()).await.decision,
        DecisionStatus::Defer
    );
    file.observations.local_generation = Some(11);
    file.observations.local_epoch = Some(
        worker
            .capture_epoch
            .load(std::sync::atomic::Ordering::SeqCst),
    );
    assert_eq!(
        worker.process(file.clone()).await.decision,
        DecisionStatus::Defer
    );
    assert_eq!(calls.requests.lock().unwrap().len(), count);
    file.observations.remote_generation = Some(21);
    file.observations.remote_epoch = file.observations.local_epoch;
    for (local, remote) in [
        (ObservationCoverage::Complete, ObservationCoverage::Partial),
        (ObservationCoverage::Partial, ObservationCoverage::Complete),
    ] {
        file.observations.local_coverage = local;
        file.observations.remote_coverage = remote;
        assert_eq!(
            worker.process(file.clone()).await.decision,
            DecisionStatus::Defer
        );
        assert_eq!(calls.requests.lock().unwrap().len(), count);
        assert!(worker.refresh_after.is_some());
    }
    file.observations.local_coverage = ObservationCoverage::Complete;
    file.observations.remote_coverage = ObservationCoverage::Complete;
    assert!(!worker.process(file).await.results.is_empty());
}

#[tokio::test]
async fn source_recovery_reopens_admission_and_accounts_keep_independent_barriers() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut a, _stop) = direct(operator);
    a.recovery_failed = true;
    a.recover_pending().await;
    assert!(!a.recovery_failed);
    let mut first = changed_file();
    first.observations.local_generation = Some(1);
    first.observations.remote_generation = Some(1);
    first.observations.local_epoch = Some(0);
    first.observations.remote_epoch = Some(0);
    assert!(!a.process(first.clone()).await.results.is_empty());
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut b, _stop_b) = direct(operator);
    b.config.roots.account_id = crate::models::AccountId("account-b".into());
    first.identity.account_id = b.config.roots.account_id.clone();
    assert!(!b.process(first).await.results.is_empty());
    assert!(a.refresh_after.is_some());
    assert!(b.refresh_after.is_some());
}

#[tokio::test]
async fn unchanged_eligible_input_is_processed_when_source_availability_returns() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    worker.sources.insert(Source::Local, None);
    worker.sources.insert(
        Source::Remote,
        Some(issue(SynchronizationIssueKind::Deferred, true)),
    );
    let file = changed_file();
    assert!(worker.process(file.clone()).await.results.is_empty());
    assert!(calls.requests.lock().unwrap().is_empty());
    worker.sources.insert(Source::Remote, None);
    assert!(!worker.process(file).await.results.is_empty());
    assert!(!calls.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn trash_refusal_requires_an_operation_dispatched_to_the_executor() {
    use crate::inventory::models::ProjectionKind;
    use crate::models::FileState;

    let (operator, calls) = mock(OperationResultStatus::Failed);
    let (mut worker, _stop) = direct(operator);
    let mut file = fixture();
    file.baseline.projection = Some(ProjectionKind::Native);
    file.environment.destination_local_parent = file.local.parent.clone();
    file.environment.destination_remote_parent_id =
        Evidence::Known(crate::models::RemoteId("parent-a".into()));
    file.environment.trash_propagation_authorized = true;
    file.remote.trashed = Evidence::Known(false);
    worker.config.trash_propagation_authorized = true;

    for state in [
        FileState::OutsideScope,
        FileState::Unknown,
        FileState::Unavailable,
        FileState::Absent,
    ] {
        file.remote.state = state;
        worker.process(file.clone()).await;
        assert!(matches!(
            worker.status.borrow().issue.as_ref().unwrap().kind,
            SynchronizationIssueKind::Deferred | SynchronizationIssueKind::DeferredFor(_)
        ));
    }
    worker.config.trash_propagation_authorized = false;
    file.remote.trashed = Evidence::Known(true);
    file.remote.version = Evidence::Known(9);
    worker.process(file.clone()).await;
    assert!(matches!(
        worker.status.borrow().issue.as_ref().unwrap().kind,
        SynchronizationIssueKind::Deferred | SynchronizationIssueKind::DeferredFor(_)
    ));
    assert!(calls.requests.lock().unwrap().is_empty());

    worker.config.trash_propagation_authorized = true;
    worker.process(file).await;
    assert_eq!(
        calls.requests.lock().unwrap()[0].operation.action,
        OperationAction::RemoveLocal
    );
    assert_eq!(
        worker.status.borrow().issue.as_ref().unwrap().kind,
        SynchronizationIssueKind::TrashRefused
    );
}

#[tokio::test]
async fn a_confirmed_directory_waits_for_metadata_and_resumes_without_another_operation() {
    use crate::{
        inventory::models::{OperationState, PendingOperation},
        models::FileKind,
    };

    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut file = fixture();
    file.local.path = Some("UEFS".into());
    file.local.name = Evidence::Known("UEFS".into());
    file.local.parent = Evidence::Known(PathBuf::new());
    file.local.kind = Evidence::Known(FileKind::Directory);
    file.local.checksum = Evidence::NotApplicable;
    file.local.size = Evidence::NotApplicable;
    file.remote.name = Evidence::Known("UEFS".into());
    file.remote.parents = Evidence::Known(vec![file.environment.remote_root_id.clone()]);
    file.remote.mime_type = Evidence::Known("application/vnd.google-apps.folder".into());
    file.remote.checksum = Evidence::NotApplicable;
    file.remote.size = Evidence::NotApplicable;
    file.baseline.local = Some(file.local.clone());
    file.baseline.remote = Some(file.remote.clone());

    file.pending_operations.push(PendingOperation {
        id: Id("confirmed-folder".into()),
        item_id: file.identity.item_id.clone().unwrap(),
        action: OperationAction::CreateLocalDirectory,
        state: OperationState::Confirmed,
        remote_id: file.remote.id.clone(),
        applied_effect: None,
        idempotency_key: None,
        recovery: None,
        recovery_diagnostic: None,
        created_at: timestamp(),
        updated_at: timestamp(),
    });
    file.remote.trashed = Evidence::NotCollected;
    assert_eq!(
        worker.process(file.clone()).await.decision,
        DecisionStatus::Defer
    );
    {
        let status = worker.status.borrow();
        assert_eq!(
            status
                .current_item
                .as_ref()
                .unwrap()
                .display_name
                .as_deref(),
            Some("UEFS")
        );
        assert_eq!(
            status.issue.as_ref().unwrap().kind,
            SynchronizationIssueKind::DeferredFor(SynchronizationWait::ItemVerification {
                source: SynchronizationVerificationSource::Remote,
                confirmed_action: Some(SynchronizationConfirmedAction::CreateLocalDirectory),
            }),
        );
    }

    file.remote.trashed = Evidence::Known(false);
    assert_eq!(worker.process(file).await.decision, DecisionStatus::NoOp);
    assert!(worker.status.borrow().issue.is_none());
    assert!(calls.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn independent_uploads_share_a_capture_and_reject_stale_replay() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut first = super::analyzer::tests::initial_local(false, true);
    first.observations.local_epoch = Some(0);
    first.observations.remote_epoch = Some(0);

    let mut second = first.clone();
    second.identity.item_id = Some(crate::models::ItemId("another-item".into()));
    second.local.name = Evidence::Known("second.txt".into());
    second.local.path = Some("folder/second.txt".into());
    second.remote.name = second.local.name.clone();
    if let Evidence::Known(identity) = &mut second.identity.local_identity {
        identity.inode += 1;
    }
    second.local.identity = second.identity.local_identity.clone();

    for file in [first.clone(), second] {
        let result = worker.process(file).await;
        assert_eq!(result.results.len(), 1, "{result:?}");
        assert_eq!(result.results[0].action, OperationAction::Upload);
        assert_eq!(result.results[0].status, OperationResultStatus::Succeeded);
    }
    assert_eq!(worker.process(first).await.decision, DecisionStatus::Defer);
    assert_eq!(calls.requests.lock().unwrap().len(), 2);
    assert!(worker.refresh_after.is_none());
}

#[tokio::test]
async fn a_noop_is_reused_only_for_the_same_decision_evidence() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut file = fixture();
    file.observations.local_epoch = Some(0);
    file.observations.remote_epoch = Some(0);
    assert_eq!(
        worker.process(file.clone()).await.decision,
        DecisionStatus::NoOp
    );
    assert_eq!(worker.unchanged.len(), 1);

    file.observations.local_generation = Some(40);
    assert_eq!(
        worker.process(file.clone()).await.decision,
        DecisionStatus::NoOp
    );
    assert!(calls.requests.lock().unwrap().is_empty());

    file = changed_file();
    file.observations.local_epoch = Some(0);
    file.observations.remote_epoch = Some(0);
    assert_eq!(worker.process(file).await.decision, DecisionStatus::Ready);
    assert!(!calls.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn finishing_the_local_scan_preserves_the_active_drive_scan() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    worker.sources.insert(Source::Local, None);
    worker.sources.insert(
        Source::Remote,
        Some(issue(
            SynchronizationIssueKind::DeferredFor(SynchronizationWait::RemoteObservation),
            true,
        )),
    );
    worker.scanning_sources.insert(Source::Remote);
    worker.settle();
    assert_eq!(
        worker.status.borrow().activity,
        SynchronizationActivity::ScanningRemote
    );
    assert_eq!(worker.status.borrow().state, SynchronizationState::Running);
    worker.scanning_sources.remove(&Source::Remote);
    worker.settle();
    assert_eq!(worker.status.borrow().state, SynchronizationState::Waiting);
    assert_eq!(
        worker.status.borrow().issue.as_ref().unwrap().kind,
        SynchronizationIssueKind::DeferredFor(SynchronizationWait::RemoteObservation)
    );
}

#[tokio::test]
async fn post_operation_verification_requires_a_fresh_complete_capture_from_each_side() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut subscription = SynchronizationSubscription {
        receiver: worker.status.subscribe(),
    };
    worker.wait_for_refresh(2);
    worker.publish(
        SynchronizationState::Waiting,
        SynchronizationActivity::None,
        None,
        None,
        Some(issue(
            SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
            true,
        )),
    );
    let expected = |local_read, remote_read| {
        Some(SynchronizationVerification {
            local_read,
            remote_read,
        })
    };
    assert_eq!(subscription.current().verification, expected(false, false));

    worker.record_capture(Source::Remote, Some(1));
    assert!(!subscription.receiver.has_changed().unwrap());
    worker.record_capture(Source::Local, Some(2));
    assert!(subscription.receiver.has_changed().unwrap());
    assert_eq!(subscription.current().verification, expected(true, false));

    let scope = Scope {
        account: worker.config.roots.account_id.clone(),
        root: worker.config.sync_root_id.clone(),
    };
    let (mut consolidator, read) = Consolidator::new(
        worker.coordinator.clone(),
        ActivityInbox::test_scope(scope.clone()),
        worker.operation_activities.clone(),
        InventoryInbox::new(crate::inventory::ActivityScope {
            account: scope.account,
            root: Some(scope.root),
        }),
        worker.analyzer_activities.clone(),
    );
    worker.coordinator.update(&worker, None);
    consolidator.publish(
        consolidation::Lifecycle::Active,
        Some(0),
        SynchronizationState::Waiting,
    );
    let public = crate::sync_view::project_root(&read.latest(), None);
    let check = public.featured.unwrap();
    assert_eq!(check.kind, crate::sync_view::ActionKind::Verify);
    assert_eq!(
        check.current_step().unwrap().kind,
        crate::sync_view::StepKind::AwaitConfirmation
    );
    assert_eq!(
        check.state,
        crate::sync_view::ActivityState::Waiting(crate::sync_view::WaitReason::Confirmation(
            SynchronizationWait::RemoteObservation
        ))
    );
    worker.record_capture(Source::Remote, Some(2));
    assert_eq!(subscription.current().verification, expected(true, true));
    worker.record_capture(Source::Local, None);
    assert_eq!(subscription.current().verification, expected(false, true));

    worker.wait_for_refresh(3);
    assert_eq!(worker.verification(), expected(false, false).unwrap());
    worker.publish(
        SynchronizationState::Idle,
        SynchronizationActivity::None,
        None,
        None,
        None,
    );
    assert_eq!(subscription.current().verification, None);
}

#[tokio::test]
async fn repeated_item_wait_keeps_its_age_and_exposes_missing_attributes() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut file = fixture();
    file.remote.trashed = Evidence::NotCollected;
    assert_eq!(
        worker.process(file.clone()).await.decision,
        DecisionStatus::Defer
    );
    let key = key(&worker.status.borrow().pending.as_ref().unwrap().item);
    worker.pending.get_mut(&key).unwrap().since = DateTime { unix_millis: 123 };
    worker.process(file.clone()).await;
    let status = worker.status.borrow().clone();
    let pending = status.pending.unwrap();
    assert_eq!(pending.since.unix_millis, 123);
    let inbox = ActivityInbox::test_scope(crate::detectors::activity::Scope {
        account: config().roots.account_id,
        root: config().sync_root_id,
    });
    let telemetry = inbox.test_source(Source::Remote);
    telemetry.test_progress(Some("current-folder".into()), 30, 2);
    worker.status.send_modify(|latest| {
        inbox.project(&mut latest.work);
    });
    assert_eq!(worker.status.borrow().pending.as_ref(), Some(&pending));
    assert_eq!(worker.status.borrow().work.analysis, status.work.analysis);
    assert!(pending.missing.contains(&SynchronizationMissingEvidence {
        source: SynchronizationVerificationSource::Remote,
        attribute: SynchronizationAttribute::Trashed,
    }));
    assert!(status.work.analysis.is_some());
    // A source update changes current work, not the identity or age of the wait.
    worker.scanning_sources.insert(Source::Remote);
    worker.settle();
    assert_eq!(
        worker
            .status
            .borrow()
            .pending
            .as_ref()
            .unwrap()
            .since
            .unix_millis,
        123
    );
    file.remote.trashed = Evidence::Known(false);
    assert_eq!(worker.process(file).await.decision, DecisionStatus::NoOp);
    assert!(worker.status.borrow().pending.is_none());
}

async fn consolidated_when(
    mut updates: Snapshots,
    predicate: impl Fn(&consolidation::RootSnapshot) -> bool,
) -> Arc<consolidation::RootSnapshot> {
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let mut current = updates.latest();
        while !predicate(&current) {
            current = updates.changed().await.expect("session closed");
        }
        current
    })
    .await
    .expect("consolidated state was not published")
}

#[tokio::test]
async fn detector_telemetry_bypasses_a_busy_operator_without_granting_coverage() {
    let calls = Arc::new(Calls::default());
    let pause = Arc::new(Pause::default());
    let handle = start(
        config(),
        Box::new(MockOperator {
            calls,
            outcome: OperationResultStatus::Succeeded,
            pause: Some(pause.clone()),
            panic: false,
        }),
        Arc::new(RwLock::new(())),
        1,
    );
    let delivery = crate::activity::CorrelationReference(crate::activity::ActivityReference {
        module: crate::activity::ActivityModule::Detectors,
        producer: 17,
        session: 6,
        account: config().roots.account_id,
        root: Some(config().sync_root_id),
        id: crate::activity::ActivityId(21),
    });
    handle
        .submit_correlated(changed_file(), Some(delivery.clone()))
        .await
        .unwrap();
    pause.started.notified().await;
    let paused = handle.status();
    let operation = paused.current_operation.unwrap().id;
    let active = handle.operation_activity();
    assert_eq!(active.len(), 2);
    assert_eq!(active[1].parent, Some(active[0].id));
    assert_eq!(active[1].execution.id.as_ref().unwrap().0, operation);
    assert_eq!(active[1].phase, operations::OperationPhase::Upload);
    assert_eq!(
        active[1].state,
        operations::OperationActivityState::Waiting(operations::OperationWait::Response)
    );
    let analysis = paused.work.analysis.unwrap();
    let snapshot = handle.analyzer_activity();
    assert_eq!(snapshot.totals.completed, 1);
    assert_eq!(snapshot.totals.in_progress, 0);
    let last = snapshot.last.unwrap();
    assert_eq!(last.status, DecisionStatus::Ready);
    assert_eq!(last.analysis.context.correlation, Some(delivery));
    assert_eq!(
        last.analysis.context.parent.as_ref().unwrap().module,
        crate::activity::ActivityModule::Orchestrator
    );
    assert_eq!(last.analysis.item.display, analysis.item);
    assert_eq!(last.analysis.item.origin, analysis.origin);
    assert_eq!(last.analysis.item.kind, analysis.kind);
    assert_eq!(last.completed_count, analysis.analyzed_items);
    assert_eq!(active[0].correlation, Some(last.correlation()));
    assert_eq!(active[1].correlation, Some(last.correlation()));
    let mut subscription = handle.subscribe();
    subscription.current();
    let remote = handle.detector_activities.test_source(Source::Remote);
    let local = handle.detector_activities.test_source(Source::Local);
    remote.test_progress(Some("Documents/Teaching".into()), 340, 4);
    remote.test_retry();
    let status = tokio::time::timeout(std::time::Duration::from_secs(2), subscription.changed())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.account_id, config().roots.account_id);
    assert_eq!(status.current_operation.unwrap().id, operation);
    assert_eq!(status.work.analysis.as_ref(), Some(&analysis));
    let scan = status.work.remote.unwrap();
    assert_eq!(scan.state, SynchronizationScanState::RetryScheduled);
    assert_eq!((scan.items, scan.pages), (340, 4));
    assert_eq!(
        scan.path.as_deref(),
        Some(std::path::Path::new("Documents/Teaching"))
    );
    assert!(status.verification.is_none());
    assert!(scan.retry_at.is_some());
    let retry_at = scan.retry_at;

    local.test_progress(Some("local/current".into()), 42, 0);
    let status = tokio::time::timeout(std::time::Duration::from_secs(2), subscription.changed())
        .await
        .unwrap()
        .unwrap();
    let local_scan = status.work.local.unwrap();
    assert_eq!(local_scan.state, SynchronizationScanState::Reading);
    assert_eq!((local_scan.items, local_scan.pages), (42, 0));
    assert_eq!(status.work.remote.unwrap().retry_at, retry_at);
    assert_eq!(status.work.analysis, Some(analysis));
    assert!(status.verification.is_none());
    use crate::detectors::activity::{Details, Origin, Phase as DetectorPhase, State};
    let local_guard = local.publisher().begin(
        Origin::Local,
        None,
        DetectorPhase::Observe,
        State::Running,
        Details::default(),
    );
    let remote_guard = remote.publisher().begin(
        Origin::Remote,
        None,
        DetectorPhase::Observe,
        State::Running,
        Details::default(),
    );
    let inventory_wait = handle
        .inventory_activities
        .waiting_for_mutex(ActivityOrigin::Operations);
    handle.submit(fixture()).await.unwrap();
    let combined = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.detectors.value.current.len() == 2
            && snapshot.inventory.value.current.len() == 1
            && snapshot.work.plan.is_some()
            && snapshot.queued_commands == Some(1)
    })
    .await;
    use crate::sync_view::{project_root, ActionKind, StepKind};
    let view = project_root(&combined, None);
    let primary = view.featured.as_ref().unwrap();
    assert_eq!(primary.kind, ActionKind::Rename);
    assert_eq!(primary.current_step().unwrap().kind, StepKind::Transfer);
    assert!(primary.related.is_some());
    for kind in [
        ActionKind::CheckLocal,
        ActionKind::CheckRemote,
        ActionKind::ReadInformation,
    ] {
        assert!(view
            .actions
            .iter()
            .any(|a| a.kind == kind && a.id != primary.id));
    }
    assert_eq!(
        combined.progress,
        consolidation::ProgressCoverage::PartiallyKnown
    );
    let coordinating = combined.coordination.as_ref().unwrap();
    assert_eq!(coordinating.phase, Phase::Execution);
    assert_eq!(coordinating.correlation, Some(last.correlation()));
    let execution = &combined.operations.value.as_ref().unwrap().current[0];
    assert_eq!(
        execution.upstream_parent.as_ref(),
        Some(&coordinating.identity)
    );
    assert_eq!(combined.analyzer.value.totals.completed, 1);

    assert_eq!(combined.work.plan.as_ref().unwrap().awaiting_dependency, 1);
    assert_eq!(
        combined.work.plan.as_ref().unwrap().remaining_steps,
        [(2, vec![1])]
    );
    assert_eq!(combined.work.operations.admitted, 2);
    assert_eq!(combined.work.operations.dispatched, 1);
    assert_eq!(combined.work.operations.confirmed, 0);
    remote.test_progress(None, 360, 5);
    let updated = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.detectors.value.revision > combined.detectors.value.revision
    })
    .await;
    assert_eq!(
        project_root(&updated, Some(&view)).featured.unwrap().id,
        primary.id
    );
    assert!(Arc::ptr_eq(&updated.analyzer, &combined.analyzer));
    assert_eq!(updated.analyzer.observed, combined.analyzer.observed);
    let slow_updates = handle.subscribe_snapshots();
    drop(inventory_wait);
    drop(local_guard);
    drop(remote_guard);
    pause.release.notify_one();
    let stopped = handle.stop().await;
    assert_eq!(stopped.work, SynchronizationWork::default());
    assert!(stopped.pending.is_none());
    assert!(handle.operation_activity().is_empty());
    let final_analysis = handle.analyzer_activity();
    assert!(final_analysis.current.is_empty());
    assert_eq!(final_analysis.totals.completed, 1);
    let closed = slow_updates.latest();
    assert_eq!(closed.lifecycle, consolidation::Lifecycle::Closed);
    assert!(closed.revision > combined.revision);
    assert!(closed.at >= combined.at);
    assert!(closed.detectors.value.current.is_empty());
    assert!(closed.operations.value.as_ref().unwrap().current.is_empty());
    assert_eq!(closed.work.operations.confirmed, 1);
    assert_eq!(closed.work.operations.abandoned_before_dispatch, 1);
    assert_eq!(combined.work.operations.confirmed, 0);
    remote.test_progress(Some("late".into()), 1, 0);
    assert_eq!(handle.status().work, SynchronizationWork::default());
}

#[tokio::test]
async fn saturated_detector_and_slow_reader_leave_functional_receipts_independent() {
    use crate::detectors::activity::{Details, Origin, Phase as DetectorPhase, State};
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let handle = start(config(), operator, Arc::new(RwLock::new(())), 4);
    let held = handle.snapshot();
    let local = handle.detector_activities.test_source(Source::Local);
    let publisher = local.publisher();
    let guards: Vec<_> = (0..150)
        .map(|_| {
            publisher.begin(
                Origin::Local,
                None,
                DetectorPhase::Observe,
                State::Running,
                Details::default(),
            )
        })
        .collect();
    let mut file = changed_file();
    file.observations.local_epoch = Some(0);
    file.observations.remote_epoch = Some(0);
    file.observations.local_coverage = ObservationCoverage::Complete;
    file.observations.remote_coverage = ObservationCoverage::Complete;
    handle.submit(file).await.unwrap();
    let after = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.work.operations.confirmed == 2 && snapshot.detectors.value.omitted > 0
    })
    .await;
    assert_eq!(calls.requests.lock().unwrap().len(), 2);
    assert_eq!(after.queued_commands, Some(0));
    assert!(after.audit.is_none());
    assert_eq!(
        after.state,
        consolidation::FunctionalState::VerificationPending
    );
    assert_eq!(after.work.operations.dispatched, 2);
    assert_eq!(after.detectors.value.current.len(), 128);
    assert!(after.revision > held.revision);
    assert_eq!(held.work.operations.confirmed, 0);
    drop(guards);
    handle.stop().await;
    let stopped = handle.snapshot();
    assert_eq!(stopped.detectors.value.recent.len(), 32);
    assert!(stopped.detectors.value.closed);
    assert!(stopped.detectors.value.current.is_empty());
    assert_eq!(stopped.work.operations.confirmed, 2);
}

#[tokio::test]
async fn empty_queue_with_missing_evidence_stays_pending_and_keeps_wait_identity() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let handle = start(config(), operator, Arc::new(RwLock::new(())), 4);
    let mut missing = fixture();
    missing.remote.trashed = Evidence::NotCollected;
    handle.submit(missing.clone()).await.unwrap();
    let first = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.work.pending_count == 1
    })
    .await;
    assert_eq!(first.state, consolidation::FunctionalState::WorkPending);
    assert_eq!(first.queued_commands, Some(0));
    assert_eq!(
        first.progress,
        consolidation::ProgressCoverage::Indeterminate
    );
    assert!(first.audit.is_none());
    assert_eq!(handle.status().pending, first.work.pending.first().cloned());
    assert!(!first.work.pending[0].missing.is_empty());
    handle.submit(missing).await.unwrap();
    let second = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.analyzer.value.totals.completed == 2
    })
    .await;
    assert_eq!(first.work.pending, second.work.pending);
    assert_eq!(second.work.operations.admitted, 0);
    assert!(calls.requests.lock().unwrap().is_empty());
    handle.stop().await;
}

#[tokio::test]
async fn unresolved_conflict_coexists_with_an_independent_plan() {
    struct ConflictOperator(MockOperator, Arc<std::sync::Mutex<Option<Snapshots>>>);

    impl Operator for ConflictOperator {
        fn record_conflict<'a>(
            &'a self,
            file: &'a File,
            _: String,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(), operations::models::OperatorError>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async move {
                let published = self.1.lock().unwrap().as_ref().unwrap().latest();
                assert!(
                    published
                        .work
                        .pending
                        .iter()
                        .any(|pending| pending.item.item_id == file.identity.item_id
                            && pending.issue.kind == SynchronizationIssueKind::Conflict),
                    "conflict attention must be published before persistence starts"
                );
                Ok(())
            })
        }

        fn recover_with<'a>(
            &'a self,
            checking: operations::RecoveryObserver<'a>,
        ) -> operations::RecoveryFuture<'a> {
            self.0.recover_with(checking)
        }

        fn execute(&self, request: ExecuteOperationRequest) -> OperationFuture<'_> {
            self.0.execute(request)
        }
    }

    let pause = Arc::new(Pause::default());
    let published = Arc::new(std::sync::Mutex::new(None));
    let handle = start(
        config(),
        Box::new(ConflictOperator(
            MockOperator {
                calls: Arc::new(Calls::default()),
                outcome: OperationResultStatus::Succeeded,
                pause: Some(pause.clone()),
                panic: false,
            },
            published.clone(),
        )),
        Arc::new(RwLock::new(())),
        4,
    );
    *published.lock().unwrap() = Some(handle.snapshots.clone());
    let mut conflicting = changed_file();
    let conflicted_id = crate::models::ItemId("conflicting-item".into());
    conflicting.identity.item_id = Some(conflicted_id.clone());
    conflicting.remote.checksum = Evidence::Known(Checksum {
        algorithm: "sha256".into(),
        value: "divergent-content".into(),
    });
    let mut other_conflict = conflicting.clone();
    other_conflict.identity.item_id = Some(crate::models::ItemId("second-conflict".into()));
    handle.submit(conflicting).await.unwrap();
    handle.submit(other_conflict).await.unwrap();
    let blocked = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.work.blocked_count == 2
    })
    .await;
    assert_eq!(blocked.queued_commands, Some(0));
    assert_eq!(
        blocked.work.pending[0].item.item_id.as_ref(),
        Some(&conflicted_id)
    );
    assert_eq!(
        blocked.work.pending[0].issue.kind,
        SynchronizationIssueKind::Conflict
    );
    handle.submit(changed_file()).await.unwrap();
    let running = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.operations.value.as_ref().unwrap().current.len() == 2
    })
    .await;
    let public = crate::sync_view::project_root(&running, None);
    assert_eq!(
        public.state.summary,
        crate::sync_view::Summary::Synchronizing
    );
    assert_eq!(public.state.attention.conflicts, 2);
    assert_eq!(public.pending[0].item.item_id, Some(conflicted_id.clone()));
    assert_eq!(running.work.pending, blocked.work.pending);
    assert_ne!(
        running.work.plan.as_ref().unwrap().item.item_id.as_ref(),
        Some(&conflicted_id)
    );
    assert_eq!(running.work.plan.as_ref().unwrap().awaiting_dependency, 1);
    pause.release.notify_one();
    let uploading = consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.plan.as_ref().is_some_and(|p| p.executing_step == 2)
            && s.operations.value.as_ref().unwrap().current.len() == 2
    })
    .await;
    let public = crate::sync_view::project_root(&uploading, Some(&public));
    assert_eq!(
        public.featured.unwrap().kind,
        crate::sync_view::ActionKind::Upload
    );
    assert_eq!(public.state.attention.conflicts, 2);
    assert_eq!(
        public.state.summary,
        crate::sync_view::Summary::Synchronizing
    );
    let stop = handle.stop();
    tokio::pin!(stop);
    tokio::select! {
        biased;
        _ = &mut stop => panic!("worker stopped before the receipt"),
        _ = consolidated_when(handle.subscribe_snapshots(), |snapshot| snapshot.lifecycle == consolidation::Lifecycle::Stopping) => {},
    }
    pause.release.notify_one();
    stop.await;
}

#[tokio::test]
async fn completed_transfer_and_applied_effect_do_not_confirm_a_step_waiting_for_persistence() {
    let pause = Arc::new(Pause {
        hold_persistence: true,
        ..Pause::default()
    });
    let handle = start(
        config(),
        Box::new(MockOperator {
            calls: Arc::new(Calls::default()),
            outcome: OperationResultStatus::Unconfirmed,
            pause: Some(pause.clone()),
            panic: false,
        }),
        Arc::new(RwLock::new(())),
        4,
    );
    handle.submit(changed_file()).await.unwrap();
    use crate::sync_view::*;
    let active = consolidated_when(handle.subscribe_snapshots(), |s| {
        s.operations.value.as_ref().unwrap().current.len() == 2
    })
    .await;
    let active_view = project_root(&active, None);
    let action = active_view.featured.as_ref().unwrap();
    assert_eq!(action.current_step().unwrap().kind, StepKind::Transfer);
    assert_eq!(action.progress.coverage, Coverage::Indeterminate);
    pause.release.notify_one();
    let persisting = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot
            .operations
            .value
            .as_ref()
            .unwrap()
            .current
            .iter()
            .any(|record| record.phase == operations::OperationPhase::PersistEffect)
    })
    .await;
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        pause.persistence_started.notified(),
    )
    .await
    .unwrap();
    let view = project_root(&persisting, Some(&active_view));
    let saving = view.featured.as_ref().unwrap();
    assert_eq!(action.id, saving.id);
    assert_eq!(saving.kind, ActionKind::Rename);
    assert_eq!(saving.current_step().unwrap().kind, StepKind::Persist);
    assert!(saving
        .current_step()
        .unwrap()
        .progress
        .quantities
        .is_empty());
    assert!(view.state.attention.unconfirmed_effects);
    let transferred = saving.last_transfer.as_ref().unwrap();
    assert_eq!(transferred.outcome, Outcome::Completed);
    assert_eq!(
        transferred.step.progress.primary,
        Some(Quantity {
            unit: Unit::BytesSubmitted,
            processed: 16,
            total: Some(16)
        })
    );
    assert_eq!(saving.progress.coverage, Coverage::Indeterminate);
    let operations = persisting.operations.value.as_ref().unwrap();
    assert!(operations.recent.iter().any(|record| {
        record.phase == self::operations::OperationPhase::Upload && record.progress.is_some()
    }));
    assert!(!operations.current[0].effect_persisted);
    assert_eq!(persisting.work.operations.confirmed, 0);
    assert_eq!(
        persisting.work.plan.as_ref().unwrap().awaiting_dependency,
        1
    );
    pause.persistence_release.notify_one();
    let unconfirmed = consolidated_when(handle.subscribe_snapshots(), |snapshot| {
        snapshot.work.operations.unconfirmed == 1
    })
    .await;
    let terminal = project_root(&unconfirmed, Some(&view));
    assert!(!terminal.actions.iter().any(|a| a.id == saving.id));
    assert!(terminal
        .recent
        .iter()
        .any(|r| r.id == saving.id && r.outcome == Outcome::Unconfirmed));
    assert_ne!(terminal.state.convergence, Convergence::Confirmed);
    assert_eq!(unconfirmed.work.operations.confirmed, 0);
    assert_eq!(unconfirmed.work.operations.abandoned_before_dispatch, 1);
    assert_eq!(
        unconfirmed.work.pending[0].issue.kind,
        SynchronizationIssueKind::RecoveryRequired
    );
    handle.stop().await;
}

#[tokio::test]
#[ignore = "manual timing fixture for the incremental cost of consolidated snapshot publication"]
async fn consolidated_publication_cost() {
    use consolidation::Lifecycle;
    use std::{hint::black_box, time::Instant};

    // Record the same Analyzer invocation and source progress in each measured run.
    const ITEMS: usize = 4096;
    const TRIALS: usize = 7;
    let file = fixture();
    let display = SynchronizationItem {
        item_id: file.identity.item_id.clone(),
        local_path: None,
        display_name: None,
        remote_id: None,
    };
    for (name, sample, read, trace) in [
        ("module contracts", false, false, false),
        ("consolidated, unread", true, false, false),
        ("consolidated, read", true, true, false),
        ("consolidated, diagnostic", true, true, true),
    ] {
        let mut times = Vec::with_capacity(TRIALS);
        for trial in 0..=TRIALS {
            let coordinator = Coordinator::new(&config());
            let scope = Scope {
                account: config().roots.account_id,
                root: config().sync_root_id,
            };
            let detectors = ActivityInbox::test_scope(scope.clone());
            let inventory = InventoryInbox::new(crate::inventory::ActivityScope {
                account: scope.account.clone(),
                root: Some(scope.root.clone()),
            });
            let operations = OperationsInbox::new(OperationsScope {
                account: scope.account.clone(),
                root: scope.root.clone(),
            });
            let analyzer = AnalyzerInbox::new(scope);
            let local = detectors.test_source(Source::Local);
            let remote = detectors.test_source(Source::Remote);
            let (mut consolidator, receiver) = Consolidator::new(
                coordinator,
                detectors,
                operations,
                inventory,
                analyzer.clone(),
            );
            consolidator.set_test_trace(trace);
            let start = Instant::now();
            for item in 1..=ITEMS {
                black_box(analyzer.analyze(&file, display.clone(), ActivityContext::default()));
                if item % 128 == 0 {
                    local.test_progress(None, item as u64, 0);
                    remote.test_progress(None, item as u64, (item / 128) as u64);
                    if sample {
                        consolidator.publish(
                            Lifecycle::Active,
                            Some(0),
                            SynchronizationState::Idle,
                        );
                        if read {
                            black_box(receiver.latest());
                        }
                    }
                }
            }
            if trial > 0 {
                times.push(start.elapsed().as_micros());
            }
            if sample {
                assert_eq!(receiver.latest().revision, (ITEMS / 128) as u64);
                assert_eq!(
                    receiver.latest().analyzer.value.totals.completed,
                    ITEMS as u64
                );
            }
        }
        times.sort_unstable();
        eprintln!(
            "{name}: {} us median, {}–{} us ({} trials; {} items)",
            times[TRIALS / 2],
            times[0],
            times[TRIALS - 1],
            TRIALS,
            ITEMS
        );
    }
}

fn completed_round(source: Source, epoch: Option<u64>, paths: &[&str]) -> pending::CompletedRound {
    pending::CompletedRound {
        retained_items: Default::default(),
        source,
        epoch,
        retained_paths: paths.iter().map(PathBuf::from).collect(),
    }
}

#[tokio::test]
async fn vanished_provisional_path_wait_retires_only_after_current_complete_batches() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    worker
        .capture_epoch
        .store(1, std::sync::atomic::Ordering::SeqCst);
    worker.wait_for_refresh(1);
    let mut stale = fixture();
    stale.identity.item_id = None;
    stale.identity.remote_id = None;
    stale.local.path = Some("intermediate/sub".into());
    stale.observations.local_epoch = Some(0);
    stale.observations.remote_epoch = Some(0);
    // This wait predates invalidation. An old queued File must neither create
    // another wait nor remove existing work before current evidence arrives.
    worker.block(
        SynchronizationItem {
            item_id: None,
            remote_id: None,
            local_path: stale.local.path.clone(),
            display_name: None,
        },
        issue(
            SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
            true,
        ),
    );
    worker.process(stale).await;
    assert_eq!(worker.pending.len(), 1);
    let mut final_file = fixture();
    final_file.observations.local_epoch = Some(1);
    final_file.observations.remote_epoch = Some(1);
    assert_eq!(
        worker.process(final_file).await.decision,
        DecisionStatus::NoOp
    );
    assert_eq!(worker.pending.len(), 1);
    worker
        .reconciliation
        .complete(completed_round(Source::Local, Some(0), &[]));
    worker
        .reconciliation
        .complete(completed_round(Source::Remote, Some(1), &[]));
    worker.reconcile_pending();
    assert_eq!(
        worker.pending.len(),
        1,
        "pre-effect absence cannot retire the wait"
    );
    worker.record_capture(Source::Local, Some(1));
    worker.reconcile_pending();
    assert_eq!(
        worker.pending.len(),
        1,
        "capture admission is not batch completion"
    );
    worker
        .reconciliation
        .complete(completed_round(Source::Local, Some(1), &["final/sub"]));
    worker.reconcile_pending();
    worker.settle();
    assert!(worker.pending.is_empty());
    assert!(worker.blockers.is_empty());
    assert_eq!(worker.status.borrow().state, SynchronizationState::Idle);
    assert!(calls.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn reconciliation_preserves_real_conditions_and_unavailable_or_owned_paths() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let anonymous = |path: &str| SynchronizationItem {
        item_id: None,
        remote_id: None,
        local_path: Some(path.into()),
        display_name: None,
    };
    let fresh = issue(
        SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
        true,
    );
    worker.block(anonymous("still-present"), fresh.clone());
    worker.block(anonymous("inventory-owned"), fresh.clone());
    worker.block(
        anonymous("conflict"),
        issue(SynchronizationIssueKind::Conflict, false),
    );
    let registered = SynchronizationItem {
        item_id: Some(crate::models::ItemId("registered".into())),
        ..anonymous("registered")
    };
    worker.block(registered.clone(), fresh.clone());
    worker.block(anonymous("vanished"), fresh);
    let mut round = completed_round(
        Source::Local,
        Some(0),
        &["still-present", "inventory-owned"],
    );
    round.retained_items.insert(registered);
    worker.reconciliation.complete(round);
    worker
        .reconciliation
        .complete(completed_round(Source::Remote, None, &[]));
    worker.reconcile_pending();
    assert_eq!(worker.pending.len(), 5);
    worker
        .reconciliation
        .complete(completed_round(Source::Remote, Some(0), &[]));
    worker.block(
        anonymous("recovery"),
        issue(SynchronizationIssueKind::RecoveryRequired, false),
    );
    worker.reconcile_pending();
    assert_eq!(
        worker.pending.len(),
        6,
        "uncertain effects prevent retirement"
    );
    worker.blockers.remove(&key(&anonymous("recovery")));
    worker.pending.remove(&key(&anonymous("recovery")));
    worker.reconcile_pending();
    assert_eq!(worker.pending.len(), 4);
    assert!(!worker.pending.contains_key(&key(&anonymous("vanished"))));
}

#[tokio::test]
async fn identical_terminal_failure_does_not_execute_again_on_new_round_numbers() {
    let (operator, calls) = mock(OperationResultStatus::Failed);
    let (mut worker, _stop) = direct(operator);
    let mut file = changed_file();
    // Use one operation so the failed input has no verified intermediate mutation.
    file.local.name = fixture().local.name;
    file.observations.local_epoch = None;
    file.observations.remote_epoch = None;
    worker.process(file.clone()).await;
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
    for generation in 1..20 {
        let mut repeated = file.clone();
        repeated.observations.local_generation = Some(generation);
        repeated.observations.remote_generation = Some(generation);
        repeated.inventory_revision = Some(100 + generation);
        repeated
            .pending_operations
            .push(crate::inventory::models::PendingOperation {
                id: Id(format!("failed-{generation}")),
                item_id: repeated.identity.item_id.clone().unwrap(),
                action: OperationAction::UpdateRemoteContent,
                state: crate::inventory::models::OperationState::Failed,
                remote_id: repeated.identity.remote_id.clone(),
                applied_effect: None,
                idempotency_key: None,
                recovery: None,
                recovery_diagnostic: None,
                created_at: timestamp(),
                updated_at: timestamp(),
            });
        assert!(worker.process(repeated).await.results.is_empty());
    }
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
    assert!(
        !worker.pending.is_empty(),
        "rate limiting must preserve the failure"
    );
    file.local.size = Evidence::Known(123);
    worker.process(file).await;
    assert_eq!(
        calls.requests.lock().unwrap().len(),
        2,
        "new evidence must allow a new attempt"
    );
}

#[tokio::test]
async fn queue_completion_barriers_retire_a_provisional_wait_after_both_batches() {
    let (operator, calls) = mock(OperationResultStatus::Failed);
    let handle = start(config(), operator, Arc::new(RwLock::new(())), 4);
    let mut failure = changed_file();
    failure.observations.local_epoch = Some(0);
    failure.observations.remote_epoch = Some(0);
    handle.submit(failure).await.unwrap();
    consolidated_when(handle.subscribe_snapshots(), |s| s.work.pending_count == 1).await;
    let epoch = handle.collection_epoch();
    assert_eq!(epoch, 1);
    let mut stale = fixture();
    stale.identity.item_id = None;
    stale.identity.remote_id = None;
    stale.local.path = Some("intermediate/obsolete".into());
    stale.observations.local_epoch = Some(0);
    stale.observations.remote_epoch = Some(0);
    handle.submit(stale).await.unwrap();
    consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.pending_count == 1 && s.queued_commands == Some(0)
    })
    .await;
    // Invalidated queue entries no longer mint a second, obsolete item wait.
    assert!(!handle.snapshot().work.pending.iter().any(
        |p| p.item.local_path.as_deref() == Some(std::path::Path::new("intermediate/obsolete"))
    ));
    handle
        .source_capture(Source::Local, Some(epoch))
        .await
        .unwrap();
    handle
        .source_capture(Source::Remote, Some(epoch))
        .await
        .unwrap();
    handle
        .complete_round(completed_round(Source::Local, Some(epoch), &[]))
        .await
        .unwrap();
    let local_only = consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.verification.local_read && s.work.verification.remote_read
    })
    .await;
    assert_eq!(local_only.work.pending_count, 1);
    assert!(local_only.work.awaiting_refresh);
    handle
        .complete_round(completed_round(Source::Remote, Some(epoch), &[]))
        .await
        .unwrap();
    let reconciled = consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.pending_count == 1 && !s.work.awaiting_refresh
    })
    .await;
    assert_eq!(
        reconciled.work.pending[0].issue.kind,
        SynchronizationIssueKind::OperationFailed
    );
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
    handle.stop().await;
}

#[tokio::test]
async fn stale_batches_do_not_replace_a_held_execution_failure_with_a_refresh_wait() {
    let (operator, calls) = mock(OperationResultStatus::Failed);
    let (mut worker, _stop) = direct(operator);
    let mut file = changed_file();
    file.local.name = fixture().local.name;
    file.observations.local_epoch = Some(0);
    file.observations.remote_epoch = Some(0);
    worker.process(file.clone()).await;
    let failure = worker.pending.values().next().unwrap().clone();
    assert_eq!(
        failure.issue.kind,
        SynchronizationIssueKind::OperationFailed
    );
    worker.process(file.clone()).await;
    assert_eq!(worker.pending.values().next(), Some(&failure));
    file.observations.local_epoch = Some(1);
    file.observations.remote_epoch = Some(1);
    worker.process(file).await;
    assert_eq!(worker.pending.values().next(), Some(&failure));
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn complete_empty_batches_release_refresh_without_another_file_to_process() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    worker.wait_for_refresh(2);
    let item = SynchronizationItem {
        item_id: None,
        remote_id: None,
        local_path: Some("temporary".into()),
        display_name: None,
    };
    worker.block(
        item,
        issue(
            SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
            true,
        ),
    );
    worker
        .reconciliation
        .complete(completed_round(Source::Local, Some(1), &[]));
    worker
        .reconciliation
        .complete(completed_round(Source::Remote, Some(1), &[]));
    worker.reconcile_pending();
    assert_eq!(worker.refresh_after, Some(2));
    assert_eq!(worker.pending.len(), 1);
    worker
        .reconciliation
        .complete(completed_round(Source::Local, Some(2), &[]));
    worker
        .reconciliation
        .complete(completed_round(Source::Remote, Some(2), &[]));
    worker.reconcile_pending();
    worker.settle();
    assert!(worker.refresh_after.is_none());
    assert!(!worker.affected.pending());
    assert!(worker.pending.is_empty() && worker.blockers.is_empty());
    assert_eq!(worker.status.borrow().state, SynchronizationState::Idle);
    assert!(calls.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn observation_invalidation_never_downgrades_an_uncertain_effect_to_an_ordinary_wait() {
    struct Invalidated(Box<dyn Operator>);
    impl Operator for Invalidated {
        fn recover_with<'a>(
            &'a self,
            observer: operations::RecoveryObserver<'a>,
        ) -> operations::RecoveryFuture<'a> {
            self.0.recover_with(observer)
        }
        fn execute<'a>(&'a self, request: ExecuteOperationRequest) -> OperationFuture<'a> {
            Box::pin(async move {
                let mut result = self.0.execute(request).await;
                result.error.as_mut().unwrap().code = "ObservationInvalidated".into();
                result
            })
        }
    }
    for status in [
        OperationResultStatus::Failed,
        OperationResultStatus::Unconfirmed,
    ] {
        let (operator, calls) = mock(status);
        let (mut worker, _stop) = direct(Box::new(Invalidated(operator)));
        let outcome = worker.process(changed_file()).await;
        assert_eq!(outcome.results[0].status, status);
        assert_eq!(calls.requests.lock().unwrap().len(), 1);
        assert_eq!(
            worker.status.borrow().issue.as_ref().unwrap().kind,
            if status == OperationResultStatus::Unconfirmed {
                SynchronizationIssueKind::RecoveryRequired
            } else {
                SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations)
            }
        );
    }
}

#[tokio::test]
async fn a_policy_change_rejects_queued_evidence_before_dispatch() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut file = fixture();
    file.local.checksum = Evidence::Known(Checksum {
        algorithm: "sha256".into(),
        value: "new".into(),
    });
    worker
        .on_demand
        .store(true, std::sync::atomic::Ordering::Release);
    assert_eq!(worker.process(file).await.decision, DecisionStatus::Defer);
    assert!(calls.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn discarded_candidates_retire_transient_work_independently_of_old_reason_or_identity() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    for (index, kind) in [
        SynchronizationIssueKind::Deferred,
        SynchronizationIssueKind::PreconditionFailed,
        SynchronizationIssueKind::DeferredFor(SynchronizationWait::LocalObservation),
        SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
    ]
    .into_iter()
    .enumerate()
    {
        worker.block(
            SynchronizationItem {
                item_id: Some(crate::models::ItemId(format!("old-{index}"))),
                remote_id: None,
                local_path: Some(format!("old-{index}").into()),
                display_name: None,
            },
            issue(kind, true),
        );
    }
    worker
        .reconciliation
        .complete(completed_round(Source::Local, Some(0), &[]));
    worker
        .reconciliation
        .complete(completed_round(Source::Remote, Some(0), &[]));
    worker.reconcile_pending();
    assert!(worker.pending.is_empty());
    assert!(worker.blockers.is_empty());
}

#[tokio::test]
async fn subtree_reservation_excludes_a_parent_while_an_unrelated_effect_progresses() {
    let calls = Arc::new(Calls::default());
    let pause = Arc::new(Pause::default());
    let mut configuration = config();
    configuration.roots.max_concurrent_operations = std::num::NonZeroUsize::new(4).unwrap();
    let handle = start(
        configuration,
        Box::new(MockOperator {
            calls: calls.clone(),
            outcome: OperationResultStatus::Succeeded,
            pause: Some(pause.clone()),
            panic: false,
        }),
        Arc::new(RwLock::new(())),
        8,
    );
    let content_file = |id: &str, path: &str| {
        let mut file = fixture();
        file.identity.item_id = Some(crate::models::ItemId(id.into()));
        file.identity.remote_id = Some(crate::models::RemoteId(id.into()));
        file.remote.id = file.identity.remote_id.clone();
        file.remote.parents = Evidence::Known(vec![crate::models::RemoteId("drive-root".into())]);
        file.local.name = Evidence::Known(
            PathBuf::from(path)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .into(),
        );
        file.remote.name = file.local.name.clone();
        file.baseline.remote = Some(file.remote.clone());
        file.local.path = Some(path.into());
        file.baseline.local = Some(file.local.clone());
        file.local.checksum = Evidence::Known(Checksum {
            algorithm: "sha256".into(),
            value: "edited".into(),
        });
        file
    };
    handle
        .submit(content_file("child", "d/x.txt"))
        .await
        .unwrap();
    consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.operations.dispatched == 1
    })
    .await;
    let mut parent = content_file("parent", "d");
    parent.local.kind = Evidence::Known(crate::models::FileKind::Directory);
    parent.remote.mime_type = Evidence::Known("application/vnd.google-apps.folder".into());
    parent.local.checksum = Evidence::NotApplicable;
    parent.local.size = Evidence::NotApplicable;
    parent.remote.checksum = Evidence::NotApplicable;
    parent.remote.size = Evidence::NotApplicable;
    parent.local.name = Evidence::Known("d".into());
    parent.remote.name = parent.local.name.clone();
    parent.local.parent = Evidence::Known(PathBuf::new());
    parent.baseline.local = Some(parent.local.clone());
    parent.baseline.remote = Some(parent.remote.clone());
    parent.local.name = Evidence::Known("e".into());
    parent.local.path = Some("e".into());
    let _demand = handle.demand(crate::models::ItemId("parent".into()));
    handle.submit(parent.clone()).await.unwrap();
    handle
        .submit(content_file("sibling", "unrelated.txt"))
        .await
        .unwrap();
    consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.operations.dispatched == 2
            && s.work.queued_plans == 1
            && calls.requests.lock().unwrap().len() == 2
    })
    .await;
    assert!(!calls
        .requests
        .lock()
        .unwrap()
        .iter()
        .any(|r| r.operation.item_ref.0 == "parent"));
    pause.release.notify_waiters();
    consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.operations.confirmed == 2 && s.work.active_plans == 0
    })
    .await;
    assert_eq!(
        calls.requests.lock().unwrap().len(),
        2,
        "a queued conflicting plan must be reobserved after a verified write"
    );
    handle.submit(parent).await.unwrap();
    consolidated_when(handle.subscribe_snapshots(), |s| {
        s.work.operations.dispatched == 3
            && calls
                .requests
                .lock()
                .unwrap()
                .iter()
                .any(|r| r.operation.item_ref.0 == "parent")
    })
    .await;
    assert!(calls
        .requests
        .lock()
        .unwrap()
        .iter()
        .any(|r| r.operation.item_ref.0 == "parent"));
    pause.release.notify_one();
    handle.stop().await;
}

#[tokio::test]
async fn superseded_queued_evidence_never_reintroduces_work_for_its_old_location() {
    let (operator, calls) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    assert_eq!(
        worker.process(fixture()).await.decision,
        DecisionStatus::NoOp
    );
    worker
        .observations
        .local(&[], ObservationCoverage::Complete);
    let mut stale = changed_file();
    stale.observations.local_epoch = Some(0);
    stale.observations.remote_epoch = Some(0);
    worker.wait_for_refresh(1);
    assert_eq!(worker.process(stale).await.decision, DecisionStatus::Defer);
    assert!(worker.pending.is_empty());
    assert!(worker.blockers.is_empty());
    assert!(calls.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn reused_namespace_does_not_retain_work_for_a_discarded_identity() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let item = |id: &str| SynchronizationItem {
        item_id: Some(crate::models::ItemId(id.into())),
        remote_id: None,
        local_path: Some("reused.txt".into()),
        display_name: None,
    };
    worker.block(item("old"), issue(SynchronizationIssueKind::Deferred, true));
    let mut round = completed_round(Source::Local, Some(0), &["reused.txt"]);
    round.retained_items.insert(item("new"));
    worker.reconciliation.complete(round);
    worker
        .reconciliation
        .complete(completed_round(Source::Remote, Some(0), &[]));
    worker.reconcile_pending();
    assert!(worker.pending.is_empty());
    assert!(worker.blockers.is_empty());
}

#[tokio::test]
async fn verified_writes_invalidate_related_transient_work_but_preserve_conflicts_and_independent_waits(
) {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let provisional = |path: &str| SynchronizationItem {
        item_id: None,
        remote_id: None,
        local_path: Some(path.into()),
        display_name: None,
    };
    worker.block(
        provisional("d/new.txt"),
        issue(SynchronizationIssueKind::Deferred, true),
    );
    worker.block(
        provisional("unrelated.txt"),
        issue(SynchronizationIssueKind::Deferred, true),
    );
    worker.block(
        provisional("d/conflict.txt"),
        issue(SynchronizationIssueKind::Conflict, false),
    );
    let mut file = fixture();
    file.local.path = Some("d".into());
    file.local.name = Evidence::Known("d".into());
    file.local.parent = Evidence::Known(PathBuf::new());
    file.local.kind = Evidence::Known(crate::models::FileKind::Directory);
    file.local.checksum = Evidence::NotApplicable;
    file.local.size = Evidence::NotApplicable;
    file.remote.parents = Evidence::Known(vec![file.environment.remote_root_id.clone()]);
    file.remote.name = file.local.name.clone();
    file.remote.mime_type = Evidence::Known("application/vnd.google-apps.folder".into());
    file.remote.checksum = Evidence::NotApplicable;
    file.remote.size = Evidence::NotApplicable;
    file.environment.destination_local_parent = file.local.parent.clone();
    file.environment.destination_remote_parent_id =
        Evidence::Known(file.environment.remote_root_id.clone());
    file.baseline.local = Some(file.local.clone());
    file.baseline.remote = Some(file.remote.clone());
    file.remote.name = Evidence::Known("e".into());
    let result = worker.process(file).await;
    assert_eq!(result.results.len(), 1);
    assert!(!worker.pending.contains_key(&key(&provisional("d/new.txt"))));
    assert!(worker
        .pending
        .contains_key(&key(&provisional("unrelated.txt"))));
    assert!(worker
        .pending
        .contains_key(&key(&provisional("d/conflict.txt"))));
}

#[tokio::test]
async fn incomplete_reanalysis_cannot_replace_a_durable_conflict_with_transient_work() {
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let (mut worker, _stop) = direct(operator);
    let mut file = changed_file();
    file.remote.checksum = Evidence::Unavailable;
    file.observations.remote_coverage = ObservationCoverage::Partial;
    let item = SynchronizationItem {
        item_id: file.identity.item_id.clone(),
        remote_id: file.identity.remote_id.clone(),
        local_path: file.local.path.clone(),
        display_name: None,
    };
    worker.block(
        item.clone(),
        issue(SynchronizationIssueKind::Conflict, false),
    );
    let since = worker.pending.get(&key(&item)).unwrap().since;
    assert_eq!(analyzer::analyze(&file).status, DecisionStatus::Defer);
    let outcome = worker.process(file).await;
    assert_eq!(outcome.decision, DecisionStatus::Defer);
    let pending = worker.pending.get(&key(&item)).unwrap();
    assert_eq!(pending.issue.kind, SynchronizationIssueKind::Conflict);
    assert_eq!(pending.since, since);
    assert_eq!(
        worker.blockers.get(&key(&item)).unwrap().1.kind,
        SynchronizationIssueKind::Conflict
    );
    for kind in [
        SynchronizationIssueKind::Deferred,
        SynchronizationIssueKind::PreconditionFailed,
        SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
    ] {
        worker.block(item.clone(), issue(kind, true));
        assert_eq!(
            worker.pending.get(&key(&item)).unwrap().issue.kind,
            SynchronizationIssueKind::Conflict
        );
    }
}

#[tokio::test]
async fn durable_conflicts_exist_in_the_initial_snapshot_before_any_worker_or_provider_round() {
    let configuration = config();
    let scope = Scope {
        account: configuration.roots.account_id.clone(),
        root: configuration.sync_root_id.clone(),
    };
    let (operator, _) = mock(OperationResultStatus::Succeeded);
    let item = SynchronizationItem {
        item_id: Some(crate::models::ItemId("persisted".into())),
        remote_id: None,
        local_path: Some("old.txt".into()),
        display_name: None,
    };
    let handle = start_guarded(
        configuration.clone(),
        operator,
        Arc::new(RwLock::new(())),
        8,
        None,
        Restored {
            initial_sync: Default::default(),
            conflicts: vec![SynchronizationPending {
                item,
                issue: issue(SynchronizationIssueKind::Conflict, false),
                since: DateTime { unix_millis: 123 },
                missing: vec![],
            }],
        },
        ActivityChannels {
            detectors: ActivityInbox::test_scope(scope),
            inventory: InventoryInbox::new(crate::inventory::ActivityScope {
                account: configuration.roots.account_id,
                root: Some(configuration.sync_root_id),
            }),
        },
    );
    // No await: the newly spawned worker cannot have run on this test's runtime.
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.work.conflicts, 1);
    assert_eq!(snapshot.work.pending[0].since.unix_millis, 123);
    handle.stop().await;
}

#[tokio::test]
async fn metadata_occ_invalidation_preserves_conflicts_but_real_store_failures_remain_errors() {
    struct ConflictResult(OperatorErrorKind);
    impl Operator for ConflictResult {
        fn record_conflict<'a>(
            &'a self,
            _: &'a File,
            _: String,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(), operations::models::OperatorError>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async move {
                Err(operations::models::OperatorError {
                    code: self.0,
                    detail: None,
                    retryable: false,
                    effect: crate::models::ExecutionEffect::NotApplied,
                })
            })
        }
        fn recover_with<'a>(
            &'a self,
            _: operations::RecoveryObserver<'a>,
        ) -> operations::RecoveryFuture<'a> {
            Box::pin(async { Ok(vec![]) })
        }
        fn execute(&self, _: ExecuteOperationRequest) -> OperationFuture<'_> {
            Box::pin(async { unreachable!("conflicts never authorize effects") })
        }
    }
    for (error, expected) in [
        (
            OperatorErrorKind::ObservationInvalidated,
            SynchronizationIssueKind::Conflict,
        ),
        (
            OperatorErrorKind::Unavailable,
            SynchronizationIssueKind::OperationFailed,
        ),
    ] {
        let (mut worker, _stop) = direct(Box::new(ConflictResult(error)));
        let mut file = changed_file();
        file.remote.checksum = Evidence::Known(Checksum {
            algorithm: "sha256".into(),
            value: "independent-content".into(),
        });
        let outcome = worker.process(file.clone()).await;
        assert_eq!(outcome.decision, DecisionStatus::Conflict);
        assert_eq!(worker.pending.values().next().unwrap().issue.kind, expected);
        if error == OperatorErrorKind::ObservationInvalidated {
            assert_eq!(worker.process(file).await.decision, DecisionStatus::Defer);
        }
    }
}

#[tokio::test]
async fn uncertain_effect_retires_unstarted_conflicting_plans_and_preserves_recovery() {
    let (operator, calls) = mock(OperationResultStatus::Unconfirmed);
    let (mut worker, _stop) = direct(operator);
    let file = changed_file();
    worker.process_correlated(file.clone(), None).await;
    let first = worker.queued.pop_front().unwrap();
    let mut waiting = file;
    waiting.identity.item_id = Some(crate::models::ItemId("waiting".into()));
    worker.process_correlated(waiting, None).await;
    assert_eq!(worker.queued.len(), 1);
    let Ok(flight) = worker.next_step(first).await else {
        panic!("first operation must dispatch");
    };
    let result = worker
        .operator
        .execute_controlled(flight.request.clone(), flight.guard.clone())
        .await;
    let failed = worker.complete_step(flight, result);
    assert!(failed.halted);
    assert!(worker.queued[0].halted);
    assert_eq!(worker.queued[0].dispatched, 0);
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
    assert!(worker
        .pending
        .values()
        .any(|pending| pending.issue.kind == SynchronizationIssueKind::RecoveryRequired));
    let waiting = worker.queued.pop_front().unwrap();
    assert!(worker.next_step(waiting).await.is_err());
    assert_eq!(calls.requests.lock().unwrap().len(), 1);
}
