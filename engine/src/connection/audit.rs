//! Session-local admission for overlapping explicit functional audits.
use super::*;
use crate::{
    detectors::Detectors,
    orchestrator::{consolidation::AuditEvidence, OrchestratorHandle},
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
    pub(super) async fn run(
        &self,
        detectors: &Arc<Detectors>,
        worker: &Weak<OrchestratorHandle>,
        requested: Instant,
    ) -> EngineResult<SynchronizationAudit> {
        let stopped = || synchronization::error(SynchronizationErrorKind::Stopped);
        let unavailable = || synchronization::error(SynchronizationErrorKind::InventoryUnavailable);
        let mut last = self.0.lock().await;
        let worker = worker
            .upgrade()
            .filter(|w| !w.is_finished())
            .ok_or_else(stopped)?;
        let key = (
            worker.coordinator.capture_revision(),
            worker.collection_epoch(),
        );
        if let Some(last) = last
            .as_ref()
            .filter(|last| last.key == key && last.finished >= requested)
        {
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
        let result = tokio::task::spawn_blocking(move || detectors.audit(key.1, &identity))
            .await
            .map_err(|_| EngineError::new(EngineErrorKind::Internal))
            .and_then(|r| r.map_err(|_| unavailable()));
        let mut audit = worker.coordinator.audit.lock().unwrap();
        audit.running = false;
        if worker.is_finished() {
            return Err(stopped());
        }
        if key
            != (
                worker.coordinator.capture_revision(),
                worker.collection_epoch(),
            )
        {
            return Err(unavailable());
        }
        audit.failed = result.is_err();
        if let Ok(value) = &result {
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
