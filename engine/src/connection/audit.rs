//! Session-local admission for explicit and capture-driven functional audits.
use super::*;
use crate::{
    detectors::Detectors,
    orchestrator::{
        consolidation::{AuditEvidence, FunctionalState, Lifecycle},
        OrchestratorHandle,
    },
    SynchronizationAudit, SynchronizationErrorKind,
};
use std::{sync::Weak, time::Instant};
use tokio::sync::Mutex;

type Key = (u64, u64);

struct Last {
    key: Key,
    finished: Instant,
    result: EngineResult<SynchronizationAudit>,
}

#[derive(Default)]
pub(super) struct Audits(Mutex<Option<Last>>);

impl Audits {
    pub(super) fn observe(
        self: &Arc<Self>,
        detectors: Arc<Detectors>,
        worker: &Arc<OrchestratorHandle>,
    ) {
        *worker.coordinator.horizon.lock().unwrap() = Some(detectors.horizon());
        let mut updates = worker.subscribe_snapshots();
        let worker = Arc::downgrade(worker);
        let audits = self.clone();
        tokio::spawn(async move {
            let mut attempted = None;
            loop {
                let root = updates.latest();
                if root.lifecycle == Lifecycle::Closed {
                    break;
                }
                let key = (root.horizon.revision, root.epoch);
                if root.lifecycle == Lifecycle::Active
                    && root.horizon.complete_epoch.is_some_and(|e| e >= root.epoch)
                    && root.queued_commands == Some(0)
                    && root.work.plan.is_none()
                    && !matches!(
                        root.state,
                        FunctionalState::Failed | FunctionalState::Unavailable
                    )
                    && attempted != Some(key)
                {
                    attempted = Some(key);
                    let _ = audits
                        .run(&detectors, &worker, Some(key), Instant::now())
                        .await;
                }
                if updates.changed().await.is_none() {
                    break;
                }
            }
        });
    }

    pub(super) async fn run(
        &self,
        detectors: &Arc<Detectors>,
        worker: &Weak<OrchestratorHandle>,
        automatic: Option<Key>,
        requested: Instant,
    ) -> EngineResult<SynchronizationAudit> {
        let stopped = || synchronization::error(SynchronizationErrorKind::Stopped);
        let unavailable = || synchronization::error(SynchronizationErrorKind::InventoryUnavailable);
        let mut last = self.0.lock().await;
        let worker = worker
            .upgrade()
            .filter(|w| !w.is_finished())
            .ok_or_else(stopped)?;
        let horizon = detectors.horizon();
        let key = (horizon.borrow().revision, worker.collection_epoch());
        if automatic.is_some_and(|expected| expected != key) {
            return Err(unavailable());
        }
        if let Some(last) = last.as_ref().filter(|last| {
            last.key == key
                && (last.finished >= requested || automatic.is_some() && last.result.is_ok())
        }) {
            return last.result.clone();
        }
        let identity = worker
            .config()
            .expected_root_identity
            .clone()
            .ok_or_else(|| {
                synchronization::error(SynchronizationErrorKind::InvalidConfiguration)
            })?;
        worker.coordinator.audit.lock().unwrap().running = true;
        let detectors = detectors.clone();
        let mut result = tokio::task::spawn_blocking(move || detectors.audit(key.1, &identity))
            .await
            .map_err(|_| EngineError::new(EngineErrorKind::Internal))
            .and_then(|r| r.map_err(|_| unavailable()));
        let mut audit = worker.coordinator.audit.lock().unwrap();
        audit.running = false;
        if worker.is_finished() {
            return Err(stopped());
        }
        if key != (horizon.borrow().revision, worker.collection_epoch()) {
            return Err(unavailable());
        }
        audit.failed = result.is_err();
        if let Ok(value) = &mut result {
            audit.evidence = Some(Arc::new(AuditEvidence {
                audit: value.clone(),
                horizon: key.0,
                requested,
            }));
        }
        *last = Some(Last {
            key,
            finished: Instant::now(),
            result: result.clone(),
        });
        result
    }
}
