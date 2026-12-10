use super::*;
use crate::detectors::{
    CaptureEntries, ContextConfig, Detectors, Observation, PathRoot, ScopeCapture,
};
use std::future::Future;
use std::{
    os::unix::fs::MetadataExt,
    sync::atomic::{AtomicU64, Ordering},
};

async fn notified(notify: &tokio::sync::Notify) {
    tokio::time::timeout(std::time::Duration::from_secs(5), notify.notified())
        .await
        .unwrap();
}

async fn fixture() -> (Orchestrator, watch::Sender<bool>, Arc<TestPause>) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let directory = std::env::temp_dir().join(format!(
        "drivesync-autonomous-audit-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let root = directory.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let (operator, _) = super::super::tests::mock(OperationResultStatus::Succeeded);
    let (mut worker, stop) = super::super::tests::direct(operator);
    worker.config.roots.local_root = root.clone();
    let metadata = std::fs::symlink_metadata(&root).unwrap();
    worker.config.expected_root_identity = Some(crate::models::LocalIdentity {
        mount_id: None,
        device_id: metadata.dev(),
        inode: metadata.ino(),
        birth_ns: crate::models::birth_ns(&metadata),
    });
    let detectors = Arc::new(
        Detectors::open(ContextConfig {
            verified_portal_root: false,
            on_demand: false,
            inventory_directory: directory.join("inventory"),
            inventory_activity: None,
            account_id: worker.config.roots.account_id.clone(),
            provider_id: worker.config.provider_id.clone(),
            sync_root_id: worker.config.sync_root_id.clone(),
            local_root: PathRoot(root),
            remote_root_id: worker.config.roots.remote_root_id.clone(),
            local_root_available: true,
            remote_available: true,
            initial_association_authorized: false,
            trash_propagation_authorized: false,
        })
        .unwrap(),
    );
    worker.coordinator.horizon.set(detectors.horizon()).unwrap();
    for source in [Source::Local, Source::Remote] {
        let capture = ScopeCapture {
            collect_epoch: 0,
            account_id: worker.config.roots.account_id.clone(),
            provider_id: worker.config.provider_id.clone(),
            sync_root_id: worker.config.sync_root_id.clone(),
            local_root: worker.config.roots.local_root.clone(),
            remote_root_id: worker.config.roots.remote_root_id.clone(),
            generation: 1,
            coverage: ObservationCoverage::Complete,
            observed_at: timestamp(),
            entries: if source == Source::Local {
                CaptureEntries::Local(vec![])
            } else {
                CaptureEntries::Remote(vec![])
            },
        };
        detectors
            .clone()
            .contextualize_batch(Observation::Capture(Box::new(capture)), None)
            .await
            .unwrap();
        worker.sources.insert(source, None);
        worker.record_capture(source, Some(0));
        worker.reconciliation.complete(pending::CompletedRound {
            retained_items: Default::default(),
            source,
            epoch: Some(0),
            retained_paths: Default::default(),
        });
    }
    let pause = Arc::new(TestPause::default());
    worker.audits.detectors = Some(detectors);
    worker.audits.pause = Some(pause.clone());
    (worker, stop, pause)
}

async fn request(
    tx: &mpsc::Sender<Command>,
    requested: Instant,
) -> tokio::sync::oneshot::Receiver<EngineResult<SynchronizationAudit>> {
    let (reply, receive) = tokio::sync::oneshot::channel();
    tx.send(Command::Audit(requested, reply)).await.unwrap();
    receive
}

#[tokio::test]
async fn autonomous_empty_root_coalesces_overlapping_requests_and_allows_later_explicit_check() {
    let (mut worker, stop, pause) = fixture().await;
    let coordinator = worker.coordinator.clone();
    let gate = worker.admission.clone();
    let (tx, rx) = mpsc::channel(32);
    let task = tokio::spawn(async move {
        worker.run(rx, Arc::default()).await;
    });
    notified(&pause.entered).await; // No readers or subscribers have been created.
    assert!(gate.try_lock().is_err());
    let first = request(&tx, Instant::now()).await;
    let second = request(&tx, Instant::now()).await;
    pause.resume.notify_one();
    assert!(first.await.unwrap().unwrap().initial_complete);
    assert!(second.await.unwrap().unwrap().initial_complete);
    assert_eq!(pause.runs.load(Ordering::SeqCst), 1);
    assert!(
        coordinator
            .audit
            .lock()
            .unwrap()
            .evidence
            .as_ref()
            .unwrap()
            .audit
            .initial_complete
    );
    let later = request(&tx, Instant::now()).await;
    notified(&pause.entered).await;
    assert_eq!(pause.runs.load(Ordering::SeqCst), 2);
    pause.resume.notify_one();
    assert!(later.await.unwrap().unwrap().initial_complete);
    stop.send_replace(true);
    task.await.unwrap();
}

#[tokio::test]
async fn waiting_audit_yields_to_queued_work_and_does_not_fail_an_operation() {
    let (mut worker, stop, pause) = fixture().await;
    let gate = worker.admission.clone();
    let held = gate.lock().await;
    let mut file = super::super::tests::changed_file();
    file.environment.local_root = PathRoot(worker.config.roots.local_root.clone());
    let (tx, rx) = mpsc::channel(32);
    tx.send(Command::File(Box::new(file), None)).await.unwrap();
    let explicit = request(&tx, Instant::now()).await;
    let coordinator = worker.coordinator.clone();
    let task = tokio::spawn(async move {
        worker.run(rx, Arc::default()).await;
        worker
    });
    assert_eq!(pause.runs.load(Ordering::SeqCst), 0);
    drop(held);
    notified(&pause.entered).await;
    pause.resume.notify_one();
    explicit.await.unwrap().unwrap();
    stop.send_replace(true);
    let worker = task.await.unwrap();
    assert!(worker.operation_counts.confirmed > 0);
    assert_eq!(worker.operation_counts.unconfirmed, 0);
    assert!(!coordinator.audit.lock().unwrap().failed);
}

#[tokio::test]
async fn changed_horizon_and_stop_reject_a_result_while_other_accounts_continue() {
    let (mut first, stop_first, pause_first) = fixture().await;
    let (mut second, stop_second, pause_second) = fixture().await;
    let coordinator = first.coordinator.clone();
    let horizon = coordinator.horizon.get().unwrap().clone();
    let (tx, rx) = mpsc::channel(32);
    let (_tx2, rx2) = mpsc::channel(32);
    let task1 = tokio::spawn(async move {
        first.run(rx, Arc::default()).await;
    });
    let task2 = tokio::spawn(async move {
        second.run(rx2, Arc::default()).await;
    });
    notified(&pause_first.entered).await;
    notified(&pause_second.entered).await;
    pause_second.resume.notify_one();
    stop_second.send_replace(true);
    task2.await.unwrap(); // Account two is not held by account one's running audit.
    horizon.fetch_add(1, Ordering::SeqCst);
    let explicit = request(&tx, Instant::now()).await;
    pause_first.resume.notify_one();
    notified(&pause_first.entered).await;
    assert!(coordinator.audit.lock().unwrap().evidence.is_none());
    stop_first.send_replace(true);
    pause_first.resume.notify_one();
    assert_eq!(
        explicit.await.unwrap().unwrap_err().kind,
        EngineErrorKind::Synchronization(SynchronizationErrorKind::Stopped)
    );
    task1.await.unwrap();
    assert!(coordinator.audit.lock().unwrap().evidence.is_none());
    assert!(!coordinator.audit.lock().unwrap().running);
}

#[tokio::test]
async fn eligibility_requires_delivered_rounds_coverage_and_no_functional_blockers() {
    let (mut worker, _stop, _) = fixture().await;
    assert!(worker.audit_eligible());
    worker.reconciliation.invalidate(Source::Remote);
    assert!(!worker.audit_eligible());
    worker.reconciliation.complete(pending::CompletedRound {
        retained_items: Default::default(),
        source: Source::Remote,
        epoch: Some(0),
        retained_paths: Default::default(),
    });
    worker.recovery_failed = true;
    assert!(!worker.audit_eligible());
    worker.recovery_failed = false;
    worker.refresh_after = Some(1);
    assert!(!worker.audit_eligible());
    worker.refresh_after = None;
    worker.record_capture(Source::Local, None);
    assert!(!worker.audit_eligible());
}

#[tokio::test]
async fn operation_and_assisted_inventory_write_wait_for_running_audit() {
    let (mut worker, stop, pause) = fixture().await;
    let gate = worker.admission.clone();
    let directory = worker
        .config
        .roots
        .local_root
        .parent()
        .unwrap()
        .join("inventory");
    let account = worker.config.roots.account_id.clone();
    let mut file = super::super::tests::changed_file();
    file.environment.local_root = PathRoot(worker.config.roots.local_root.clone());
    let (tx, rx) = mpsc::channel(32);
    let task = tokio::spawn(async move {
        worker.run(rx, Arc::default()).await;
        worker
    });
    notified(&pause.entered).await;
    let waiting = gate.lock();
    tokio::pin!(waiting);
    assert!(
        std::future::poll_fn(|cx| std::task::Poll::Ready(waiting.as_mut().poll(cx)))
            .await
            .is_pending()
    );
    tx.send(Command::File(Box::new(file), None)).await.unwrap();
    pause.resume.notify_one();
    let admission = waiting.await;
    let inventory = Inventory::open(InventoryConfig {
        directory,
        account_id: account,
    })
    .unwrap();
    let lease = inventory
        .execution_lease()
        .expect("audit released Inventory before admission");
    drop(lease);
    drop(admission);
    let explicit = request(&tx, Instant::now()).await;
    notified(&pause.entered).await;
    pause.resume.notify_one();
    explicit.await.unwrap().unwrap();
    stop.send_replace(true);
    let worker = task.await.unwrap();
    assert!(worker.operation_counts.confirmed > 0);
    assert_eq!(worker.operation_counts.unconfirmed, 0);
}

#[tokio::test]
async fn inventory_contention_is_not_retried_without_progress_and_explicit_request_can_retry() {
    let (mut worker, _stop, _) = fixture().await;
    worker.audits.pause = None;
    let inventory = Inventory::open(InventoryConfig {
        directory: worker
            .config
            .roots
            .local_root
            .parent()
            .unwrap()
            .join("inventory"),
        account_id: worker.config.roots.account_id.clone(),
    })
    .unwrap();
    let lease = inventory.execution_lease().unwrap();
    assert!(worker.run_audit(Instant::now()).await.is_err());
    assert!(!worker.audit_eligible());
    assert!(worker.coordinator.audit.lock().unwrap().failed);
    drop(lease);
    assert!(!worker.audit_eligible());
    assert!(
        worker
            .run_audit(Instant::now())
            .await
            .unwrap()
            .initial_complete
    );
    assert!(!worker.coordinator.audit.lock().unwrap().failed);
    assert!(!worker.audit_eligible());
}

#[tokio::test]
async fn inconclusive_result_is_not_confirmation_or_a_retry_loop() {
    let (mut worker, _stop, _) = fixture().await;
    worker.audits.pause = None;
    worker.capture_epoch.fetch_add(1, Ordering::SeqCst);
    let result = worker.run_audit(Instant::now()).await.unwrap();
    assert!(!result.initial_complete);
    assert!(!result.coverage_complete);
    assert!(!worker.audit_eligible());
    assert!(!worker.coordinator.audit.lock().unwrap().failed);
}
