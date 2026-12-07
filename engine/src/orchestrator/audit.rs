//! Worker-owned audit policy. Inventory's nonblocking execution lease remains unchanged.
use super::*;
use crate::{EngineError, EngineErrorKind, EngineResult};
use std::time::Instant;

type Key = (u64, u64);
pub(super) struct Last {
    key: Key,
    finished: Instant,
    result: EngineResult<SynchronizationAudit>,
}
#[derive(Default)]
pub(super) struct Audits {
    #[cfg(test)]
    pub(super) pause: Option<Arc<TestPause>>,
    pub(super) detectors: Option<Arc<crate::detectors::Detectors>>,
    pub(super) last: Option<Last>,
    pub(super) requests: Vec<(
        Instant,
        tokio::sync::oneshot::Sender<EngineResult<SynchronizationAudit>>,
    )>,
}

pub(super) fn stopped() -> EngineError {
    error(SynchronizationErrorKind::Stopped)
}
fn error(kind: SynchronizationErrorKind) -> EngineError {
    EngineError::new(EngineErrorKind::Synchronization(kind))
}

impl Orchestrator {
    fn audit_key(&self) -> Key {
        (
            self.coordinator.capture_revision(),
            self.capture_epoch.load(std::sync::atomic::Ordering::SeqCst),
        )
    }

    /// Eligibility is worker state, never a sampled public Idle status. The queue and
    /// admission gate are checked separately before acquiring functional resources.
    pub(super) fn audit_eligible(&self) -> bool {
        let key = self.audit_key();
        self.active_items.is_empty()
            && self.audits.detectors.is_some()
            && self.config.expected_root_identity.is_some()
            && !*self.stop.borrow()
            && !self.recovery_failed
            && self.blockers.is_empty()
            && self.scanning_sources.is_empty()
            && self.sources.len() == 2
            && self.sources.values().all(Option::is_none)
            && self.refresh_after.is_none()
            && !self.affected.pending()
            && self.reconciliation.current(key.1)
            && [Source::Local, Source::Remote].iter().all(|source| {
                self.complete_captures
                    .get(source)
                    .is_some_and(|epoch| *epoch >= key.1)
            })
            && self.audits.last.as_ref().is_none_or(|last| last.key != key)
    }

    /// Called only by the coordinator with no active plans and account admission. Blocking
    /// verification is drained before releasing the gate, even when shutdown is requested.
    pub(super) async fn run_audit(
        &mut self,
        requested: Instant,
    ) -> EngineResult<SynchronizationAudit> {
        let key = self.audit_key();
        if let Some(last) = self
            .audits
            .last
            .as_ref()
            .filter(|last| last.key == key && last.finished >= requested)
        {
            return last.result.clone();
        }
        let detectors = self.audits.detectors.clone().ok_or_else(stopped)?;
        let identity = self
            .config
            .expected_root_identity
            .clone()
            .ok_or_else(|| error(SynchronizationErrorKind::InvalidConfiguration))?;
        {
            let mut state = self.coordinator.audit.lock().unwrap();
            state.running = true;
            state.failed = false;
        }
        #[cfg(test)]
        if let Some(pause) = &self.audits.pause {
            pause.runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            pause.entered.notify_one();
            pause.resume.notified().await;
        }
        let preferences = self.config.preferences;
        let mut result = tokio::task::spawn_blocking(move || {
            let _duration = crate::performance::Sample::begin("convergence_audit");
            detectors.audit_with_preferences(key.1, &identity, preferences)
        })
        .await
        .map_err(|_| EngineError::new(EngineErrorKind::Internal))
        .and_then(|result| {
            result.map_err(|_| error(SynchronizationErrorKind::InventoryUnavailable))
        });
        if let Ok(value) = &mut result {
            value.roots.max_concurrent_operations = self.config.roots.max_concurrent_operations;
        }
        let mut state = self.coordinator.audit.lock().unwrap();
        state.running = false;
        let result = if *self.stop.borrow() {
            Err(stopped())
        } else if key != self.audit_key() {
            // A detector may consolidate while verification runs. Retain historical
            // evidence, but never attest a horizon other than the one admitted.
            Err(error(SynchronizationErrorKind::InventoryUnavailable))
        } else {
            state.failed = result.is_err();
            if let Ok(value) = &result {
                state.evidence = Some(Arc::new(consolidation::AuditEvidence {
                    audit: value.clone(),
                    horizon: key.0,
                    requested,
                }));
            }
            result
        };
        self.audits.last = Some(Last {
            key,
            finished: Instant::now(),
            result: result.clone(),
        });
        result
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct TestPause {
    pub(super) runs: std::sync::atomic::AtomicU64,
    pub(super) entered: tokio::sync::Notify,
    pub(super) resume: tokio::sync::Notify,
}

#[cfg(test)]
mod tests;
